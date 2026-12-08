# Design of OpenRig FX

What the suite is made of, the choices behind it, and how a bundle is
checked before it ships.

## One description, every format

A plugin is a Rust type implementing `orx_plugin::Plugin`: a static
`PluginInfo` (ports, ranges, units, choices, smoothing, presets, view
metadata) and a real-time `process`. Nothing else describes it:

- the LV2 Turtle files (manifest, plugin, presets) are generated from
  `PluginInfo` by `orx_lv2::ttl`, so indices, symbols, ranges and presets
  cannot drift between code and metadata;
- the JACK standalone names its ports and parses `--set`, `--preset` and
  `--cc` from the same description;
- port indices and symbols are a public contract (presets and rigs refer
  to them): each plugin keeps a `ports.lock` file its tests compare
  against, and ports are only ever appended.

`orx_plugin::Runner` is the part of a host every format would otherwise
reimplement, so the LV2 wrapper, the JACK client and the tests all drive
plugins through it: block splitting with events moved to the right piece,
parameter sanitising (NaN, range, integer, choice), flush-to-zero, a
click-free 10 ms bypass on the `lv2:enabled` port with the dry signal
delayed by the reported latency, recovery from non-finite output (silence
and a reset, counted), latency reporting and rate-limited view streams.
The latency port gives the latency after the run, so a mode that changes
it (the flanger's thru-zero, the Drop's Tight and Quality) reports the new
value from the run its crossfade starts in: a host compensating the other
paths fades along with the plugin, in step.
Because the wrappers are thin, "the LV2 plugin sounds like the tests" is
checked rather than hoped: the tremolo's tests compare the C ABI output
with the runner's, and the OpenRig host check compares OpenRig's effect
chain with it, both bit-exact.

## A hand-written LV2 binding

`orx-lv2` is written against the LV2 C headers, without binding crates:

- the C surface is small (descriptor, instantiate, connect, run,
  activate, extension data, state, URID, atoms), and owning it keeps
  every `unsafe` block next to the reason it is sound;
- panics are caught at the C boundary (`panic = "unwind"` in release):
  a plugin that panics passes its input through from then on instead of
  taking the host down;
- `export_lv2!` turns a list of plugin types into the descriptor table of
  one cdylib, so a plugin's LV2 crate is one line.

`urid:map` is required only by plugins with atom ports or state, and
`lv2:hardRTCapable` is declared only when the plugin sets `hard_rt`, which
its conformance test enforces against the RT suite below. `cargo xtask
bundle` runs the plugin tests before building, so no bundle is assembled
from a plugin whose claim is untested.

## Real-time safety

The contract of `process` is no allocation, lock, system call, unbounded
loop or panic. `orx-dsp` types allocate in constructors only, for the
largest size they will ever need. `orx-test` enforces it:

- an allocator that fails the test when the audio path allocates or frees;
- random parameter automation, every preset, hostile inputs (full-scale
  DC and noise, denormals, a sub-sonic sine, NaN and infinity with
  recovery), reset determinism, and the same output whether the host
  sends blocks of 1, 7, 64 or 1000 frames.

### Bypass and trails

The `Runner` crossfades bypass changes. A plugin with `TRAILS` (the echo)
is not cut on bypass: its input fades out with the same gains as the
crossfade while its output keeps playing over the dry signal, so the
repeats ring out. It keeps running while `is_ringing()` says its loop
still holds sound, at most `TRAIL_LIMIT_S` (30 s, for a runaway
feedback), after which a 10 ms fade silences it and the runner goes idle.
Trails need a plugin without latency. The plate, the spring and the hall use the same model. The conformance suite checks that
every preset of a trails plugin goes idle and silent after a bypass.

OR Splinter has no trails on purpose: a glitch replaces the signal, and a
stutter that kept playing after the footswitch turned it off would be a
fault on a stage. The runner crossfades its output instead (10 ms), and
the reset after bypass drops any capture. OR Freeze does the same: a
bypassed freeze lets go of what it holds.

## DSP choices

Coefficients are designed in `f64` and signals processed in `f32`; LFO
phases are kept in `f64`. Smoothing is per sample. Filters are TPT state
variable filters (stable under fast modulation). Models are stated as
equations in each plugin's documentation, and tests check them
analytically (exact nulls, an LFO against its closed form, an allpass sum
below -110 dB) as well as against golden files.

Saturation inside a feedback loop is anti-aliased with first-order
antiderivative anti-aliasing (`orx_dsp::adaa`): a curve supplies its
value and its integral, and the waveshaper outputs the divided difference
of the integral, computed in `f64` with a midpoint fallback for tiny
steps. It costs half a sample of delay, which the echo does not
compensate (it shifts the repeats by 10 µs at 48 kHz).

High-gain clipping (OR Drive) combines both remedies: the waveshaper
runs at four times the rate (two IIR half-band stages) through the same
first-order antiderivative form. On a 2 kHz tone at full gain the folded
power drops from −17 dB (plain curve at the sample rate) to −51 to −61 dB
of the output. A clean signal summed with a clipped one (overdrive) goes
through the same rate changes and the same half-sample mean, so the two
stay aligned.

Circuit models (OR Green Drive, OR Black Dist) solve the schematic instead of a curve.
Each capacitor is a trapezoidal companion (conductance `2C/T` and a
current source) whose voltage and current are the state, so the whole
circuit is its bilinear transform, and a control that changes a part
moves on from where the capacitors are. A diode pair in an op-amp's
feedback leaves one implicit equation per sample, `g·v + I(v) = i`,
monotonic in `v`: Newton's method from the extrapolated last two
samples, kept inside a bracket of the root (bisecting when a step leaves
it, and tightening it to where the diodes alone would carry the current
before any exponential could overflow), converges in about two
evaluations (`orx_dsp::circuit`). Linear parts (tone networks) solve in
closed form; an op-amp with its own limits (gain-bandwidth as a single
pole, slew rate, rails) is a trapezoidal step in closed form too. No
antiderivative form applies to an implicit equation, so the rate is the
remedy for aliasing: four times when the circuit's own capacitors roll
the harmonics off before the decimation (diodes in the feedback), eight
times when the diodes clip to ground into a square whose edges are
shorter than a sample. A small-signal test checks the
whole model against the circuit's nodal equations evaluated in the
frequency domain.

A circuit model clips at volts, and it takes full scale as 1 V. An
interface's full scale is its maximum input level instead, often +6 to
+16 dBu, so the same guitar would drive the model softer than the pedal
on a hot interface. The drives (OR Green Drive, OR Black Dist, OR Drive)
take that level on an `input_level` port with the
`openrig:inputCalibration` role, which the host sets from its own
calibration and hides (`orx_plugin::calibration`, `docs/OPENRIG-VIEWS.md`).
The input is scaled into volts before the circuit and the output scaled
back after it, so only how hard the circuit is driven changes; the
default, −0.79 dBu (a 1 V peak sine), is exactly 1 on both sides, and
keeps every golden file bit-exact.

Pitch shifting (OR Drop) stays in the time domain, for two reasons.
Latency: a guitarist feels a down-tuning above about 10 ms, and a
frequency-domain shifter needs windows of several periods of the lowest
note (100 ms and more for a 41 Hz low E) to resolve it. And patents:
US 20250193632 / EP 4567785 (and the granted US 12689866), "filterbank
pitch shifter", cover splitting the input into a bank of band-pass
filters and resynthesising each band with oscillators at the shifted
frequencies, the approach the earlier OR Capo plan had chosen (sub-band
phase scaling). OR Drop has no filterbank, no analysis into bands, no
oscillator and no resynthesis: it reads the input from one delay line
at the pitch ratio with a four-point interpolator, and keeps the read
head around a fixed delay by jumping one detected period at a time,
crossfaded (pitch-synchronous overlap, the family of methods published
since the 1980s as PSOLA and WSOLA). Every output sample is input audio,
resampled and spliced. This is an engineering reading of the published
titles and abstracts, not a legal opinion; the claims should be read by
someone qualified before any commercial release.

The method in brief (`orx_dsp::pitch`, shared with OR Shimmer):

- The period is the shortest lag of the normalised autocorrelation, on
  a copy decimated to about 12 kHz, within 90 % of the best one, up to
  33 ms (a single note down to 30 Hz, or a power chord on B1, whose
  common period is two periods of the root). Every 256 samples, on the
  newest input; a lag at the full rate is refined at each splice where
  the head reads, made fractional with a parabola through the
  correlations around it (a whole-sample jump on a period of 145.6
  samples would raise the pitch by about 4 cents).
- The head drifts by `1 − r` samples per sample. Downwards it jumps one
  period towards the newest input when it is half a period past the
  centre, upwards one period back early enough that the fading-out head
  never overtakes the input. Crossfades are raised cosines as long as
  the period, at most 6 ms (Tight) or 12 ms (Quality).
- The centre is the latency reported on `lv2:latency`: 6 ms in Tight,
  14 ms in Quality. A downward jump needs a period of delay behind the
  newest input, so a period longer than twice the centre swings from
  the input to one period behind it: in Tight the delay follows the
  note below about 85 Hz (half a period on average: 7 ms on D2, 8 ms on
  B1, 12 ms on E1); in Quality it stays at 14 ms down to 36 Hz.
- The dry signal of the Mix is the input delayed by the same latency,
  so a blend stays in phase, and shift 0 is the plain delay, bit for
  bit.

Measured on steady synthetic tones (inharmonic power after the shift,
the residue of a least-squares fit of the expected harmonics): single
notes from F#1 to E4 and just-intoned power chords from B1 come out
below -54 dB in both modes, for -2, -5 and -12 semitones. Equal-tempered
chords are not periodic (the fifth beats against the root), so each
splice leaves a small seam: power chords at -36 dB (-2), -28 dB (-5)
and -23 dB (-12), a four-note major chord at -15, -9 and -4 dB. That is
the limit of any single-head time-domain shifter: Drop is for riffs,
single notes and power chords; full chords an octave down warble. Upward
shifts alias above `fs / (2r)` (the interpolator does not low-pass).

The shifter is two parts, so that several voices share one analysis:
`pitch::Analysis` holds the input history and the period detector, and
reports the pitch it found (`period`, `frequency`, `note` as a
fractional MIDI number, `confidence`); `pitch::Voice` is one read head
with its splices and crossfades, run on an analysis at its own ratio.
`pitch::Shifter` is one of each, the API Drop and Shimmer use; a voice on
a shared analysis renders the same samples as a shifter of its own (a
unit test checks it bit for bit), so Drop and Shimmer render as before.
The reported pitch goes up to 1 kHz: above the shortest splice period
(2 ms) the detector halves the lag while the half correlates as well, for
the note only, the splices keep their lag.

OR Octaver is the octave pedal, two ways on one analysis:

- **Analog** is the classic analog octave divider. A fourth-order
  Butterworth low pass at 1.3 times the tracked fundamental (gliding
  between notes, 45 Hz to 1.6 kHz) leaves the fundamental alone, the
  second harmonic 15 dB under it; a comparator with hysteresis (a third
  of the filtered signal's peak, never under -54 dBFS) arms on the rise
  and fires at the next downward zero crossing, clocking two flip-flops:
  a square at f/2 and one at f/4. They switch the polarity of the
  filtered fundamental rather than reach the output, so the sub keeps the
  note's envelope and round shape, and switching at the zero crossing
  leaves no step to alias. A gate fades the octaves out 20 ms after two
  and a half periods without a crossing, and in over 3 ms on the next.
  The octave up is the filtered fundamental full-wave rectified. Zero
  latency; chords make it glitch, as on the originals.
- **Poly** runs three voices at 0.5, 0.25 and 2 on the analysis, in the
  Tight mode (6 ms, reported to the host; the direct signal is delayed
  alike so the octaves stay in phase). Measured on steady tones: single
  notes below -40 dB of inharmonic power; equal-tempered power chords
  within 2 cents and about -23 dB at -12 (-16 dB at +12); a C major
  triad within 10 cents at about -4 dB, an open E chord within 13 cents
  at -8 dB: they warble. Longer crossfades (Quality, or 22 ms with 16 ms
  fades) change those figures by less than a dB, and a longer search
  (42 ms, the common period of an A2 triad) cleans that one chord but
  not its minor, so the engine stays as Drop has it.
- Mode changes crossfade over 20 ms; the engine left behind is reset
  once silent. The octaves share one tone low pass (300 Hz to 8 kHz); the
  direct signal is not filtered. Meters: the tracked note (MIDI number)
  and the tracking confidence.

Cost at 48 kHz: about 78 ns a frame in Analog, 141 ns in Poly.

OR Whammy is the expression-pedal bend of the classic whammy pedals, on
the same shifter:

- The pedal sets the shift between the heel and the toe intervals in
  equal semitones (a quarter of the travel on a heel-0, toe-12 setting
  is three semitones). Detune adds cents at the toe, so with both
  intervals at 0 and a 50 % mix the pedal sweeps from unison into a
  doubling. The bend follows the pedal through two one-pole lags in
  series of the Glide time: a pedal thrown heel to toe, or the 128 steps
  of a MIDI pedal, bends on an S-curve with no corner and no overshoot.
- One shifter reaches an octave up (its largest ratio). Past it, two run
  in series, the second on its own analysis of the first one's output,
  each taking half the interval: two octaves up is two octaves at twice
  the latency (12 ms in Tight). The mix's dry signal is the input
  delayed by the whole chain, so blends stay in phase; at the heel with
  no interval the output is the input delayed by the reported latency,
  bit for bit, in every layout.
- A change of mode, or across the octave between one and two shifters,
  fades the output out over 10 ms, rebuilds, waits for the second
  shifter's input to fill and fades back in: a setup change, not a
  played one. Intervals, detune, mix and the pedal move without a gap.
- Meters: the bend now (semitones, after the glide), the tracked note
  and the tracking confidence. The view is the host's pitch view, its
  shift read from the toe interval: a live bend needs a meter the view
  can read (see the PR's notes for OpenRig).

Cost at 48 kHz: about 78 ns a frame with one shifter, 150 ns with two.

OR Harmonizer plays one or two harmonies that stay in a key, on the same
analysis and shifter (`orx_dsp::pitch`); keys and scales are
`orx_dsp::scale`:

- The voices follow a *held* note, not the raw pitch. The held note is
  kept while the pitch stays within 0.7 semitone of it, so vibrato, a
  slightly sharp string or a quarter-tone bend do not flip the harmony;
  another note takes over after two detections in a row (about 11 ms at
  48 kHz), the same note in another octave after eight (a pluck's attack
  often reads an octave off for a few detections, and the harmony of
  the same pitch class is the same). The voices glide to a new interval
  on an S-curve (Glide, 6 ms by default).
- Intervals are counted in scale steps: a 3rd is major or minor as the
  key has it. A note outside the scale is harmonised like the nearest
  scale note, moved by the same number of semitones (on a tie, the
  scale note below): a chromatic passing note gets a parallel harmony,
  and a bend keeps its interval until it reaches the next scale note.
  The pentatonics have five steps to the octave, so their intervals are
  the nearest they have: a 2nd is one step, a 3rd or a 4th two, a 5th
  three, a 6th or a 7th four, an octave five. Fixed ignores the key: a
  3rd is always four semitones, a 5th seven.
- No confidence gate on the harmony itself: the analysis reports a pitch
  only when it is sure enough, and the tracker's confirmations do the
  rest. When the pitch is lost (a chord, noise, silence), the voices
  keep their last interval for 250 ms, so a fast legato line or a
  slide does not chop them, then fade out over 30 ms; they come back
  over 10 ms on the next note, already at its interval. In Fixed they
  never fade: the interval does not need a note.
- The guitar is never delayed: the dry signal is the input, the latency
  is 0 and none is reported. The voices come 6 ms (Tight) or 14 ms
  (Quality) behind, plus their own Delay (up to 50 ms, read at whole
  samples so a still delay is exact), which also makes the classic
  double-tracked twin lead. Pan is equal power; Detune adds cents to a
  voice, for a wider pair.
- Monophonic: the voices harmonise the one note the analysis tracks.
  A chord shifts as a block on whatever note the tracker holds, so its
  harmony drifts out of key; play single notes, or use Fixed for chord
  stabs. A new note is harmonised after the detection, the
  confirmations and the voice's own delay: about 20 to 40 ms into it,
  heard as a voice that blooms slightly behind the pick.
- Meters: the held note (MIDI number), the pitch's cents from it, the
  tracking confidence, and each voice's shift now (semitones, after
  glide and detune). The view is the host's pitch view; a harmonizer
  view (key and scale, a shift per voice) needs a few things from
  OpenRig (see the PR's notes).

Cost at 48 kHz: about 120 ns a frame with one voice, 160 ns with two
(measured on a loaded machine and scaled by Whammy's figure in the same
run).

Reverb decay is set as a reverberation time and applied to every delay
element of a feedback loop, all-passes included (`z⁻¹ → λ·z⁻¹`), so
every mode decays at the set rate; the frequency-dependent part is a
pair of second-order shelves per loop, centred on the crossovers, so
the decay-curve view a host draws from the roles is the plate's. The
bricks every reverb shares (all-passes and delays with a loss, the
absorbent shelves, the gains from a reverberation time, mixing matrices,
the mix law) live in `orx_dsp::reverb`; moving the plate onto them left
its golden files bit for bit the same.

OR Spring follows Välimäki, Parker and Abel (parametric spring
reverberation, 2010): each spring is a low loop (a delay, then 64
stretched first-order all-passes `(a + z⁻ᴷ)/(1 + a·z⁻ᴷ)` whose group
delay rises up to the transition near 4 kHz, then a steep low pass) and
a high loop (a shorter delay, 32 plain all-passes, a high pass: the
drip). Each echo comes out as a rising chirp and spreads further on
every round trip. Tension sets the travel time (58 to 30 ms) and the
dispersion together; each spring of the tank is a little different and
its delay wanders slowly, so two or three springs never lock. The decay
is applied to every delay element of both loops, so the measured T60
stays within 2 % of the setting. The cascades are a chain of dependent
operations: the springs are lanes of one vector, the high loop's stages
run in the same pass as the low loop's, and the stage is written
`y = a·x + (1 − a²)·d` so both of its outputs depend on the input side
by side. Three springs cost about 1.2 times one.

OR Hall is early reflections, then a late reverb. Each space (room,
hall, cathedral) has eight reflections per side, mostly off the near
walls, a few crossing from the far side, read as taps of the pre-delay
lines and scaled by the size; the late reverb is fed from a tap where
they thin out, through four all-passes per side, into an eight-line
feedback delay network mixed by a Householder reflection. The lines
are read by first-order all-pass interpolators: a cubic interpolator
takes a little of the highs on every turn, which made the high band
decay 18 % faster than set; the all-pass one is flat, and the measured
T60 stays within 0.4 % of the setting in all three spaces. Size glides
on a linear ramp eased by a one-pole, so the read heads never stop
abruptly (a bare ramp left a -45 dB kink at its end). A change of space
fades the reverb and the late input out over 25 ms, empties the
network and fades the new space in: the old tail is cut, as on
hardware reverbs, and the emptied lines fill from silence.

OR Shimmer and OR Swell (`plugins/ambient`) are one reverb with two
uses, built on OR Hall's network and OR Drop's shifter, both moved to
`orx_dsp` for it (`fdn::Tank` and `pitch::Shifter`; Hall and Drop render
bit for bit as before). The space sits between Hall's hall and its
cathedral, with no early reflections: the ambient parts want the bloom,
not the room.

OR Shimmer puts the shifter inside the loop: two of the eight lines
pass through a Quality-mode shifter (14 ms, the cleanest splices), and
the line's output becomes `cos·line + sin·shifted` of the shimmer
amount, equal power since the two are different pitches. On every pass
part of the tail moves by the interval, so a note climbs octave after
octave as it fades. The shifter's latency only lengthens the loop: the
two lines are read that much earlier, and at 0 % the loop is exactly
the plain reverb (the measured T60 within 5 % of the setting).

What keeps the loop clean and stable:

- The shifter's read head does not filter, so an octave up of anything
  above a quarter of the sample rate would fold back. What enters it is
  band-limited by an eighth-order Butterworth low pass at a fifth of the
  sample rate (and a high pass at 80 Hz, so an octave down does not pile
  up rumble): an 18 kHz note shifted up at 100 % leaves its fold at
  12 kHz more than 60 dB under the tail.
- The decay's absorbent filters act on every pass, and Tone damps the
  highs further, so each octave up decays faster than the one below:
  the climb fades out on its own rather than piling up at the top.
- A peak limiter on the shifted signal (2.0, 100 ms release) catches
  what a resonance could build. At 100 % and a 30 s decay, 30 s of
  loud noise settle to a steady level within 1.5 dB and the tail then
  falls by more than 3 dB every 2.5 s, at each interval.
- A change of interval glides (0.1 s per octave) instead of switching
  the splice mid-grain.

The octave is the clean interval: the splices fall on whole periods of
both pitches, and the shifted line stands more than 30 dB above its
neighbours 25 to 40 Hz away. A fifth splices less cleanly and spreads
by a few hertz; it is there for the classic fifth-and-octave pads, not
as the default.

OR Swell feeds the same reverb through an envelope (the auto-swell of
slow-attack pedals). A peak follower (instant attack, 30 ms release)
and a slow average of it (150 ms) watch the input: a note starts a
swell when its peak passes the threshold (-20 dBFS at no sensitivity,
-70 dBFS at full) and stands 6 dB above what was ringing; the detector
re-arms once the peak settles within 3 dB or goes quiet, so one pick
never triggers twice. The level rises as `sin²(π/2·t/T)`, no step at
either end, half at half the rise time and full at the rise time (the
tests read it back within 3 %); over a ringing note it first dips to
silence in 3 ms. After 80 ms below the threshold it closes over
100 ms. On Reverb only what feeds the reverb swells and the dry pick
keeps its attack; on All the dry note swells too (a 20 ms crossfade
between the two), like a volume pedal rolled up. Both plugins ring out
on bypass, like OR Hall.

The modulation effects share their bricks in `orx_dsp`: the LFO
shapes and the `f64` phasor (`lfo`), a one-pole lag with its own rise
and fall times (`modulation::Lag`: the tremolo's opto lamp, moved onto
it with the same arithmetic), the first-order TPT all-pass stage swept
every sample (`filter::allpass`, with an `f32` warp accurate to 2e-7
below fs/4 so twelve stages can move per sample), the 4-point Hermite
read of a delay line and an 8-point windowed-sinc one
(`delay::SincReader`), the BBD line (`bbd::Line`: compander, filters
and headroom around a delay line, shared by the chorus and the
flanger), the limiter that holds a feedback loop (`env::LoopLimiter`,
shared by the echo and the flanger), the free or tempo-synced LFO rate
(`tempo::lfo_rate`), a lamp lighting a photocell (`modulation::Lamp`:
two lags, the filament's and the cell's), the state variable filter
swept every sample (`filter::swept`), a critically damped glide for
stepped controls (`smooth::Glide`), a rotor whose speed follows its
target with separate time constants up and down (`modulation::Rotor`),
the fourth-order Linkwitz-Riley crossover (`filter::crossover`) and a
one-pole low pass whose corner moves every sample
(`OnePole::set_warped`).

OR Chorus sweeps a 7 ms delay by up to 3 ms either side with a
triangle LFO, read through the Hermite interpolator. Its BBD voicing is
the line of the compact choruses: a 2:1 compander (rectifiers averaged
over 10 ms, unity at -12 dBFS) around the line, two 7 kHz low passes
for its anti-aliasing and reconstruction filters, and a `tanh` of its
headroom with first-order antiderivative anti-aliasing. At chorus
delays a 1024-stage line is clocked above 50 kHz, so the clock-tracking
band that shapes OR Echo's analog repeats stays out of the way here;
the fixed filters are what darkens the chorus (above 10 kHz the wet
signal is 17 dB under the clean voicing's). Measured: a steady tone
keeps its level through the compander within 0.25 dB from -26 to
-2 dBFS; the optional hiss, -60 dBFS inside the compander, comes out at
-127 dBFS when nothing plays and -70 dBFS under a -10 dBFS note; the
click train's delays follow the closed-form sweep within 0.9 samples
(the tone filter's group delay). Both voicings always run, so a mode
change is a 10 ms crossfade between settled paths; the mix is
constant-power, so 0 % is bit-transparent and 100 % a vibrato.

OR Phaser runs first-order all-pass stages that share one corner,
warped once per sample. With the dry signal, `N` stages null at
`fc · tan(90° · k / N)` for odd `k`; the bilinear design keeps that
law exactly, and the tests find every notch of the 4, 6, 8 and 12-stage
chains within 2e-7 of it, more than 125 dB deep. The script voicing is
the four-stage, feedback-free phaser of the mid 1970s, swept linearly
in hertz (160 Hz to 1.6 kHz), so it lingers high and dives through the
lows; the modern one is a single run of twelve stages tapped after 4,
6, 8 and 12, swept evenly in octaves from 100 Hz to 4 kHz, with
feedback up to 85 %. All-pass stages are in phase at low frequencies,
so plain feedback would mostly swell the bass (+11.7 dB at 85 %); a
150 Hz high pass in the loop keeps it under 2 dB while the peak
between the notches rises by 10.7 dB. Both chains always run, so mode
and stage changes crossfade in 10 ms between settled signals.

OR Vibe is the lamp-and-photocell vibe of the late 1960s: four
first-order phase stages whose resistor is a photocell, with staggered
capacitors (15 nF, 220 nF, 470 pF, 4.7 nF), so each stage turns in its
own part of the spectrum. With the cell at rest the two notches the
stages make with the dry signal land within 1e-3 of the closed form,
56 times apart where four equal stages would put them 5.8 times apart.
A sine oscillator drives the lamp (`modulation::Lamp`): the filament
heats in about 8 ms and cools in about 25 ms, its light grows as the
square of its heat, and the cell's conductance (light^0.8) rises in
about 6 ms and falls in about 60 ms. Measured on a step, the chain rises
from 10 % to 90 % in 25 ms and falls back in 139 ms; under a sine drive
the conductance swings over its whole range at 0.5 Hz but only 43 % of
it at 10 Hz. That is the throb: the sweep jumps up, drifts down, and
narrows as the speed goes up. The stereo version runs both channels
through one lamp.

OR Wah is the expression-pedal wah of the classic inductor pedals,
modelled from the measured behaviour of the circuit rather than solved
node by node: one band pass whose centre, Q and level follow the pedal.
The centre moves in equal octaves from the heel frequency (350 Hz) to
the toe (2.2 kHz); the Q is the resonance control in the middle of the
travel, multiplied by `ratio^(1/2 - p)`, where the Vintage voicing's
ratio of 4 gives the classic pedal's Q of 8 at the heel and 2 at the
toe (J. O. Smith's fit of the Cry Baby's measured responses) and the
Modern one's 1.5 keeps it nearly even. The peak's level grows as the
square root of Q, tilted 3 to 4 dB toward the heel, which keeps a played
chord within about 4 dB of the dry level along the whole travel; Modern
adds the filter's low pass under the peak (-10.5 dB at DC) so the bass
stays. The filter is `filter::swept::SweptSvf`, the TPT state variable
filter with its warped frequency and damping given per sample in `f32`:
its state is the integrators', so the centre can move every sample at
any Q without zipper noise or blow-ups (it stays bounded at Q 50 swept
at 2 kHz). The measured centre, Q and peak level match the designed
curves within 1e-3 and 0.02 dB. The pedal position goes through
`smooth::Glide`, two 6 ms one-pole lags in series: the 128 steps of a
MIDI expression pedal sweep with no more energy above 6 kHz than a
perfectly smooth pedal, 30 dB less than the bare steps, and a jump from
heel to toe becomes an S-curve. The `sweep` meter reports the smoothed
position for the host's sweep view.

OR Envelope Filter is the auto-wah of the funk pedals, on the same
swept filter. The input, times the sensitivity, goes through
`env::EnvelopeFollower` with the attack and release of the controls
(each the time to cover 1 - 1/e of a step), then a fixed 3 ms lag that
smooths the ripple of the rectified signal; the measured 63 % times of
a step match the closed form of the two lags in series within 1 %. The
envelope `e` becomes a position `1 - e^(-e)` along the sweep, linear for
soft playing and settling toward the top for hard playing instead of
stopping at it, and Down turns it into its complement. The frequency
moves in equal octaves between Low and High, as the wah's. The low
pass output is scaled by `1.4·Q^(-1/4)` (a peak of `1.4·Q^(3/4)`), the
band pass's peak is `2·√Q`: on played notes every preset and both types
sit within -4 to +1 dB of the dry signal, at any resonance. The type
and direction crossfade over 20 ms. With a steady level holding the
envelope, the measured centre, Q and peak level match the design within
2e-3 and 0.05 dB in both directions.

OR Flanger has two voicings on one LFO. The BBD one sweeps a
`bbd::Line` (the chorus's line with 9 kHz filters: at flanger delays
the clock is far above the audio band) from Manual up by up to a
decade, `d = manual · 10^(depth · (1 + w)/2)`, even in octaves as a
swept clock makes it; the group delay of its two low passes and of the
anti-aliased headroom (`2√2/ω₀ + ½` samples) is taken off the read, so
the notches with the dry signal land at `(k + ½)/d` within 0.2 %. The
thru-zero one is tape flanging: the dry signal is delayed by 5 ms
(the latency, reported to the host in that mode only) and the inverted
copy moves around it, `τ = manual · (1 − depth · (1 + w))`, from Manual
behind to Manual ahead; the comb then has its notches at `k/τ`
(measured within 5e-3 of the closed form, more than 46 dB deep) and
the two cancel where they meet. At flanger delays the read heads cross
a sample every few milliseconds of a slow sweep, and a 4-point
interpolator droops by up to 2.5 dB at 16 kHz between samples: the
notches and the regenerated peaks would pulse. The lines are read by
an 8-point Kaiser-windowed sinc (β = 4, 256 phases blended linearly),
flat within 0.13 dB to a third of the sample rate at any fraction; a
12 kHz tone through the sweeping copy keeps its level within 0.03 dB.
Regeneration goes from −95 to +95 %; the input into the line is
lowered by `√(1 − fb²)` so the level holds as the peaks sharpen, and
each loop has a `LoopLimiter` (instant attack, ceiling +6 dBFS) that
only acts on a runaway: at ±95 % and the shortest Manual, an impulse
peaks under 1.8 and the tail decays. The regeneration glides over
80 ms and the stereo spread over 200 ms: faster, swinging the loop from
one sign to the other or the right LFO half a cycle makes a transient
or a chirp larger than any steady setting. On the BBD line the
compander's ripple mistracks a little with the delay (a few tenths of
a decibel at 6 kHz), as on the chips. Both voicings always run, so a
mode change crossfades in 10 ms; the LFO glides between triangle and
sine in 50 ms.

OR Rotary is the two-rotor organ cabinet (the 122 and its kin), mono
in and stereo out. The input first goes through the cabinet's tube
amplifier: `tanh(g·u + b) − tanh(b)` with a bias `b = 0.25`, so it
breaks up asymmetrically, run at twice the rate through one steep
half-band stage with first-order antiderivative anti-aliasing. The
make-up gain keeps a signal at 0.2 at its own level whatever the gain
(−6 to +30 dB), so the drive changes the grit, not the level: on
sustained partials the level moves by 0.4 dB from 0 to 100 %. A
fourth-order Linkwitz-Riley crossover at 800 Hz (the 122's) splits the
signal; its bands sum flat within 0.01 dB.

Each rotor is a moving source, after Smith, Serafin, Abel and Berners
("Doppler Simulation and the Leslie", DAFx 2002): its band is written
into a delay line and read, for each microphone, at the distance from
the rotor's mouth to that microphone over the speed of sound (343 m/s),
less the shortest such distance. The Doppler shift is not modelled, it
follows from the geometry. The horn's mouth turns 19.2 cm from the axis
and the drum's 22 cm (setBfree's figures for the 122). The microphones
are 45 cm (close, at the louvres) to 1.8 m from the axis. The horn beams
as Smith et al. measured: its level goes from 1 pointing at a
microphone to 0.2 pointing away as the square of `(1 + cos α)/2`, and a
one-pole low pass on each path closes from 16 kHz to 2.5 kHz with it
(the highs fall faster away from the axis). The drum's level goes from
1 to 0.3 linearly and it keeps its treble. The level also falls with
the distance, softened by the 15 cm width of a mouth, so close miking
is choppier than room miking without the near side blowing up. The
cabinet's walls are mirror images (the back wall 24 cm behind the axis,
the sides 36 cm on either side, reflecting 50 and 35 %), each another
moving source with its own delay and Doppler shift; Cabinet mixes them
in. The horn is heard by two microphones `spread` degrees apart and
the drum by one in front, sent to both sides. The mean square of the
direct sound and of the reflections over a turn is tabulated against
the mic distance when the plugin starts, so the level stays within
0.4 dB at any distance, spread, cabinet setting and speed.

With a 3 or 6 kHz tone, the reflections off and the microphones far,
the measured frequency swings within 1.7 % of the closed form: the
Doppler shift of the path's rate of change, `f·(1 − ω·dL/dθ / c)` (±2.4 %
at 6.67 Hz), plus the turning phase of the beam's low pass. The swing
repeats at the rotor's speed within 0.1 %.

The rotors (`modulation::Rotor`) follow their target speed with a
first-order lag. Herrera, Hanson and Abel ("Discrete Time Emulation of
the Leslie Speaker", AES 127th Convention, 2009) model it this way; the
figures their model gives, as used by setBfree, are a horn speeding up
in 0.161 s and slowing down in 0.321 s, a drum in 4.127 s and 1.371 s.
Adam Sampson measured a 122XB taking 0.9 s and 1.0 s for the horn to
change speed (up and down) and 5.5 s and 4.8 s for the drum, so a time
constant of about a quarter to a third of that. The defaults sit
between the two: horn 0.22 s up and 0.33 s down, drum 2.7 s up and
1.5 s down; Inertia scales them (about 70 % is the 122XB, about 150 %
Herrera's model). The speeds are the 122's as the HammondWiki gives
them: horn 48 and 400 rpm (0.8 and 6.67 Hz), drum 40 and 342 rpm
(Sampson's 122XB: 46 and 405, 38 and 395), so the drum turns at 83 % of the horn in chorale
and 85.5 % in tremolo. The measured speeds after a ramp match the
targets within 1e-4 Hz, and the 63 % points land at the time constants
within 1 % at 50, 100 and 200 % inertia. The brake sets both targets to
zero; near the target the speed changes by at least 0.1 Hz per second,
so a braked rotor comes to rest instead of creeping. Both rotors start
72° away from the front, near their mean level, so a cabinet loaded
with the brake on is neither at its loudest nor at its dullest.

Fast and Brake are `lv2:toggled` ports, which OpenRig offers for its
footswitches. The view is the closest the vocabulary has: an LFO view
with the horn's angle as `LfoPhase` and a `ModulationCycle` stream of
the horn's beam at each microphone over a turn, the angle as its
position. A rotor view (horn and drum speeds and their ramps) and a
footswitch role for a toggle like Fast would describe it better; the
`horn_speed` and `drum_speed` meters are there for it.

Equaliser bands are described once (`orx_eq::design::BandDef`): the
processor builds its state variable filters from the description and the
`openrig:curve` statements are generated from it, so the curve a host
draws (cookbook responses at the declared values) is the response; a
test compares the plugin's measured impulse response with that product
within 0.02 dB. Smoothed controls move the coefficients sample by
sample, which the TPT structure tolerates without zipper noise.

Tempo divisions are one shared table (`orx_plugin::tempo`): the choice
values, labels and lengths in quarter notes are the same for every
tempo-synced plugin, so a host or a preset sees one meaning per value.

Glitch effects (OR Splinter) follow the tempo through
`orx_plugin::tempo`, which gained 1/32 and 1/32T for the slice lengths
(the echo's list keeps its twelve entries: `tempo::CHOICES` is the
delay-time list, `tempo::choice` builds any other). The clock counts
quarter notes in the bar. It locks to the host's bar only when the bar
position moves between two rolling transport events: a host that sends
a tempo with a fixed bar position (OpenRig sends bar beat 0 in every
block) gives the tempo but no grid, and the press of HOLD is then beat
one, as on a hardware pedal without clock. With a grid, a press waits
for the next line of the slice grid, or starts on the line just passed
when it comes at most 40 ms (and a quarter of the slice) late: the
capture is written forward from that line, the ring of the input
supplying the samples already gone, so a late foot still cuts on the
beat.

The engines are built not to click and to cost nothing when idle:

- *Repeats* read a captured slice with Hermite interpolation; every seam
  is a raised-cosine crossfade of up to 3 ms (shorter for short slices)
  between voices (three at most, the quietest stolen), and repeat `n`
  starts exactly at `n` slice lengths, so a roll does not drift from the
  grid however long it is held. The decay (dB per repeat) and the pitch
  step (semitones per repeat, speed clamped to a quarter and four times)
  apply per repeat; Repeats 0 is endless.
- *Tape stop* reads the ring at a speed falling linearly to 0 over
  Stop Time beats; the head starts on the current sample, so the stop
  starts without any change in the sound, and the level follows the
  square root of the speed, so the end fades out instead of holding a
  DC step. Tape Start spins back up in half the stop time and joins the
  input with a 10 ms crossfade.
- *Chop* is a gate over a one-bar pattern (1/8, 1/16, triplets, gallop,
  offbeat, breakdown 3-3-2) with a duty per step and 2 ms edges.
- *Crush* holds samples at the rate set (no interpolation, the aliasing
  is the point) and rounds to the bit depth; at 16 bits and 48 kHz it
  is skipped.
- *Chaos* is drawn from a generator seeded anew for each capture (from
  the number of captures since activation): each repeat may turn
  backward, jump an octave, roll at twice or four times the rate or drop
  out, and each chop step may flip. Renders are repeatable, which keeps
  the golden files and the conformance checks deterministic.

At rest, mix 100, the output is the input bit for bit (the blends are
written `a·g + b·(1 − g)` so that both ends are exact); Splinter has no
latency.

OR Freeze holds a note with a spectral freeze. The two ways a freeze
pedal can hold a sound were compared:

- *Grain or loop with a crossfade*: play back a slice of the input in a
  loop, crossfading at each turn. Cheap, but the crossfade is heard: a
  periodic swell or dip at the loop rate (a steady partial whose period
  does not divide the loop cancels or adds up at the seam), the pick
  attack of the slice comes back on every turn, and randomising grains
  to hide it smears the pitch.
- *Spectral*: take the spectrum of the last frame played, keep each
  bin's magnitude and move each phase on at its own frequency forever,
  resynthesising by overlap-add. Nothing repeats, so there is no seam;
  a steady sine comes out as the same sine for as long as it is held.
  It costs one inverse FFT per hop, plus a little per layer and bin.

The spectral freeze was chosen. Frames are 85 ms (4096 samples at 44.1
or 48 kHz, 8192 at 96 kHz: bins of 11.7 Hz, enough to keep the partials
of a low E apart), Hann windows for analysis and synthesis, hop a
quarter frame (the squared windows sum to 1.5). The FFT is a
hand-written radix-2 real transform in `orx_dsp::fft`; the analysis
(history ring, phase vocoder, overlap-add) is in `orx_dsp::spectral`,
for a later harmonizer to share.

- *Capture.* The input always runs through a ring of a frame and a
  quarter. A press analyses three frames an eighth of a frame apart,
  ending at the press: the magnitude is their RMS, the frequency of each
  bin the phase vocoder estimate (mean of the two phase advances), the
  phase that of the last frame. So the freeze holds what was played
  just before the foot came down, not the pick noise of the next note.
- *Phase locking.* Each bin belongs to the region of a spectral peak (a
  bin louder than the two on each side, regions split at the quietest
  bin between peaks) and moves at the frequency of its peak, not its
  own estimate: the estimate of a bin more than four bins from its peak
  aliases, and those sidelobe bins would otherwise come out as faint
  partials beside the note. With it, a frozen sine nulls against the
  original sine below -60 dB.
- *No warm-up, zero latency.* The frames that already overlap the press
  are synthesised at the press, the first ones continuing the captured
  phases in time, so the freeze starts at the press in phase with what
  was playing. The dry path is never delayed and the plugin reports no
  latency; idle, the output is the input bit for bit.
- *Fades and layers.* Each layer's gain is evaluated at the centre of
  each frame and the overlap-add crossfades between frames, so no fade
  can click. The attack is a quarter sine over Attack; the release falls
  60 dB per Release, linear in decibels, and the layer is let go at
  -90 dB. Layers (eight at most, the quietest stolen) are summed in the
  frequency domain, so eight layers still cost one inverse FFT per hop.
  Each new layer lowers those already held by Layer Decay over its
  attack (a raised cosine), so a stack settles instead of growing: after
  `n` presses the first layer is `n - 1` decays down. With Layer off, a
  new freeze crossfades over the old one.
- *Footswitch.* Momentary: frozen while the switch is on (a momentary
  footswitch held, or a latching one tapped on and off). Latch: each
  press freezes and layers, holding the switch half a second releases
  everything (a momentary footswitch is needed). The switch state when
  the plugin starts is not a press. A release that falls inside a block
  waits for the first frame at or after its time, so the output does not
  depend on the block size.
- *Texture.* Each region's phase takes a random step per hop, up to
  ±Texture/2 turns, the same for all its bins: partials drift apart and
  shimmer but each keeps its shape. Uncorrelated frames add up quieter,
  so a make-up gain, computed from the overlap of the four windows and
  the correlation `sinc(2π·step)` between frames `d` hops apart, keeps
  the level (+3.1 dB at 100 %); over 20 s the level stays within 0.2 dB
  of the note at any texture.
- *Tone* is applied per bin: 12 dB per octave, a low pass from 20 kHz
  down to 400 Hz to the left, a high pass from 20 Hz up to 800 Hz to the
  right, exactly flat at the centre.
- *Spectrum stream.* Up to 15 times a second, the frozen spectrum on 64
  log-spaced bands, each the loudest bin with its two neighbours (a
  Hann-windowed sine's level within 0.1 dB wherever it falls between
  bins).

Cost: bins are held as complex values rotated by a complex step per hop
(no sine or cosine per bin), set back to their magnitudes every 64 hops
against rounding creep. On a desktop x86_64, 34 ns per frame for one
layer and 170 ns for eight (one inverse FFT of 4096 points and the bin
sums per 1024 samples); idle, 4 ns. On a Raspberry Pi 5, about three
times that is expected: under 1 % of a core for one layer, under 3 % for
eight. The work comes once per hop (21 ms), so it lands in one block:
about 0.1 ms for one layer and 0.5 ms for eight on a Pi 5, inside a
block of 64 frames (1.3 ms) or more. A press adds three forward FFTs and
up to three inverse ones in its block.

SIMD: plain loops over structure-of-arrays chunks, which LLVM vectorises.
That covers aarch64 (NEON is baseline) and the OpenRig x86_64 image
(x86-64-v3). Generic x86_64 builds pick AVX2/FMA kernels at run time for
the few loops where it matters (`orx_simd::kernel!`); without `mul_add`
both paths give the same per-lane results.

## Two families: basic and signature

The basic plugins (Echo, Plate, Spring, Hall, Shimmer, Swell, EQ, Drive,
Gate, Comp, Tremolo, Chorus, Phaser, Vibe, Wah, Flanger, Envelope Filter,
Rotary, Octaver, Whammy, Freeze, Harmonizer) are
versatile and neutral: they cover a wide range and sit in the host's
own look. The signature plugins are circuit models with a character:
the faithful circuit is the core, and one or two OpenRig touches give
it an identity, voiced with modern heavy music in mind (low tunings,
tight high gain, big clean and ambient parts). Each signature plugin is
drawn as a faceplate of its own (`openrig:family`, `openrig:faceColor`,
`openrig:knobStyle`, `openrig:order`, `openrig:tagline`; see
[OPENRIG-VIEWS.md](OPENRIG-VIEWS.md#faceplates)).

Voicing choices so far:

- **OR Green Drive.** In heavy music the mid-hump overdrive is mostly a
  boost in front of a high-gain amp: drive near 0, level up, the low end
  kept out of the amp's clipping. The circuit already boosts the mids
  and passes the lows at unity; the OpenRig touch, **Tight**, takes the
  lows out of that unity path too: two coupling sections ganged on one
  pot before the clipping stage, a 12 dB/octave high pass swept from 5 Hz
  (out of the way, even for a 41 Hz low E an octave down) to 700 Hz. The
  sweet spot is the "Tight Boost" preset: drive 0, tone 55 (bright
  enough to cut, short of fizz), level +9 dB, Tight 250 Hz, where a low E
  comes out about 20 dB lower and 1 kHz under 1 dB lower. Fat and
  Asymmetric stay as the historic variants.
- **OR Black Dist.** The OpenRig touch is the diode selector, each
  choice solved by the same circuit (the diode pair's Newton solve, or a
  plain divider without diodes), level-matched at the middle of
  Distortion so that switching compares characters, not loudness:
  - *Silicon*, the original: clipping at about 0.6 V, the tightest and
    most compressed, for fast low riffs;
  - *LED*: clipping at about 1.7 V (-7.3 dB of compensation), more open;
    a quiet note comes out 9.9 dB under a loud one against 3.4 dB through
    silicon, so picking dynamics survive;
  - *None*: no diodes, the op-amp clips on its ±3.5 V rails with its
    0.3 V/µs slew rate rounding the edges (-11.4 dB of compensation);
    rawer and fuller, the closest to a fuzzy op-amp crunch.
  At eight times the rate, a 2 kHz note at full distortion aliases at
  -58 to -64 dB (silicon), -64 to -71 dB (LED) and -73 to -80 dB (none:
  the slew rate softens the edges).
- **OR Drop.** The signature pitch pedal for low tunings: D standard to
  A standard and an octave down from a standard-tuned guitar, and dives.
  Every string moves by the same amount: presets are named after the
  standard tuning they reach (a drop tuning lowers one string only).
  The OpenRig touches are the explicit latency choice (Tight for the
  feel, Quality for 7- and 8-string guitars and octaves), reported to
  the host so a parallel path stays aligned, and the momentary Dive:
  a toggle meant for a momentary footswitch, gliding Dive To semitones
  away from Shift over Dive Time and back (a dive bomb at -24, a one-octave
  rise at +12). Faceplate: oxblood (`#4A1418`), painted,
  heavily worn (0.6), chickenhead knobs.
- **OR Splinter.** The tempo-synced glitch, for the stutters, tape stops
  and chopped breakdowns of metalcore, deathcore and breakcore. What
  guitarists use live, from hardware stutter and slicer pedals and from
  the stutter and gross-beat style effects of DAWs: one footswitch that
  does one thing on the beat (repeat, reverse or tape stop while held,
  momentary or latched by the host), the slice length from the tempo
  (1/4 to 1/32, triplets included), a repeat count with a decay and a
  pitch step per repeat for falling stutters and rising rolls, a gate
  pattern and a crusher. Left out: sequencers of many steps, per-step
  editing and scene memory, which belong to a DAW and not to a foot.
  The OpenRig touches are the Breakdown pattern (3-3-2 groups of
  sixteenths, the chug of a breakdown), Chaos (repeatable random
  reverses, octaves, rolls and dropouts), the capture that forgives a
  late foot (above), and Chop and Crush scoped to HOLD or always on.
  Faceplate: brushed gunmetal (`#3A3D42`), heavily worn (0.7), steel
  skirted knobs, the plate name drawn with the Glitch plate style, and
  the step grid view: the current bar, the slice, its repeats and their
  levels.

## Native views

The `openrig:` vocabulary ([OPENRIG-VIEWS.md](OPENRIG-VIEWS.md)) lets a
plugin state the view a host should draw, the role of each port, exact
curves and data streams. Its schema is generated from `orx_plugin::view`
(`cargo xtask vocab`); tests check that the committed schema is current,
that the generated plugin files use only defined terms, and that the
specification covers every term.

## Binary compatibility with OpenRig

The OpenRig OS image ships glibc 2.41. A bundle may only need `libc`,
`libm`, `libgcc_s`, `libdl`, `libpthread` and the dynamic loader, and no
symbol newer than the image's glibc; `xtask` reads both from the ELF
file. The tremolo and the echo need GLIBC_2.33 at most. `log10f` is
avoided: glibc 2.43 versioned it anew, so `gain_to_db` uses `logf`;
`atan2f` too, so `orx_dsp::fft::Complex::arg_turns` uses `atan2` in `f64`.
Cross builds for the Raspberry Pi 5 link against Debian bookworm's arm64
glibc (2.36) (`scripts/aarch64-sysroot.sh`), so they can never require
more than the image has.

## Plugin versions

Each plugin has its own LV2 version, `lv2:minorVersion` and
`lv2:microVersion` (the major one is in the URI: a new major is a new
plugin), declared in its `src/info.rs`. Hosts use it to choose between two
copies of a plugin: lilv keeps the highest, and so do OpenRig, Ardour,
Carla and jalv. OpenRig ships OpenRig FX built into its OS image and
installs newer releases from its store, so a release that changes a plugin
must raise its version, or the host may keep the older copy.

- A release raises `microVersion` of every plugin that changed since the
  previous release: its sources, LV2 library, ports or presets, or one of
  the crates in every bundle (`orx-dsp`, `orx-simd`, `orx-plugin`,
  `orx-lv2`). Tests, benches and goldens do not count.
- A change of ports that saved presets notice raises `minorVersion`
  instead, by two (odd minors mark unstable plugins) and `microVersion`
  goes back to 0.
- A new plugin starts at 0.2.0, the version of the suite's first plugins.
- The plugins of one crate (mono and stereo) move together.

`cargo xtask versions [BASE]` checks it against the previous release tag.
CI runs it on every pull request, where it only notes the plugins that
will need a bump while the workspace version is still the released one,
and fails once the release is prepared (the workspace version moved on);
the release workflow runs it before building, so a release cannot ship a
changed plugin under an old version. Raise the versions in the pull
request that bumps the workspace version.

## Validation pipeline

`cargo xtask bundle [--target T] [--strict]`:

| Step | Tool | Checks |
|---|---|---|
| tests | cargo | every test of the bundle's plugins (conformance, RT, golden, nulls) |
| build | cargo | release cdylib (fat LTO, one codegen unit, stripped) |
| turtle | generator | the files in the bundle are what the registry generates today |
| vocab | `orx_lv2::vocab` | no undefined `openrig:` term |
| syntax | serdi | every Turtle file parses |
| schema | lv2_validate | LV2, doap, foaf and `openrig:` schemas: no error, no warning |
| abi, glibc | readelf | allowed libraries only, newest GLIBC symbol within the image's |
| load | dlopen | descriptors in registry order; every plugin at 44.1, 48 and 96 kHz, in place and not, every preset: finite, bounded output |
| lv2lint | lv2lint | `-M pack`, warnings are errors |
| jalv | jalv, jackd | on a private `jackd -d dummy`: audio through the plugin; with `enabled=0`, the output is the input delayed by whole periods, bit-exact |

The last three need a binary of the build machine; for a foreign target
they are reported as skipped, and `--strict` turns any skip into a
failure.

`cargo xtask openrig-host OPENRIG_DIR` adds OpenRig's own host: what its
discovery reads (ports, ranges, properties, units, choices, presets,
transport input) against the description, then the audio through its
`EffectChain` against the runner, bit-exact, with tempo, parameter
changes, the plugin's own bypass, every preset, and a mono plugin run
dual mono after a stereo one.

### Notes on jalv

jalv 1.10 is driven with `-i` (no console, so SIGINT stops it) and `-x`
(fixed client name). Its console view of control values is not used: in
our runs it showed values that did not match the ports being set, while
audio and `-c SYMBOL=VALUE` behaved correctly. The jalv check therefore
judges the audio only.

The dummy server runs in synchronous mode (`jackd --sync`), and the
probe that plays and records the audio starts the signal two cycles
after its connections are made. The dummy backend is a real-time clock:
in the default asynchronous mode, a client descheduled for a period on
a busy machine (a shared CI runner) misses its cycle, and the recording
skips or tears a period; and a connection only joins the graph at the
next cycle, so a signal started at once could miss an output's first
period. The bypass check compares bit for bit, so either made it fail
now and then, on any plugin, with no fault in the plugin. Synchronous,
each cycle waits for every client, so the recording is the client's
output whatever the load. (Freewheel mode would do the same without a
clock, but switching it on and off for each recording sometimes left
jackd 1.9 with no process thread at all.)

## The JACK standalone

`orx-standalone` runs one plugin as a JACK client through the runner.
libjack is loaded at run time (the `jack` crate with dynamic loading, as
OpenRig does), so builds need no JACK files. Control changes reach the
audio thread through a wait-free SPSC queue; meters come back through
atomics. MIDI CCs map to parameters over their range, MIDI events are
forwarded to plugins that take them, and the JACK transport (or
`--bpm`) becomes `time:Position` events, sent when it changes. Its
end-to-end test runs `orx-run` on a dummy server and checks the
modulation envelope and a live parameter change from the recorded audio.
