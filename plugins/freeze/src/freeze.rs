//! The plugin: the footswitch logic around the engine, the levels.

use crate::engine::Engine;
use crate::info::{FREEZE_INFO, HOLD_TO_RELEASE_S, Mode, SPECTRUM_BINS};
use orx_dsp::Smoother;
use orx_plugin::{Config, Context, Param, Plugin, PluginInfo, PortKind};

#[derive(Debug, Clone, Copy)]
struct Ix {
    freeze: usize,
    mode: usize,
    attack: usize,
    release: usize,
    layer: usize,
    layer_decay: usize,
    texture: usize,
    tone: usize,
    level: usize,
    dry: usize,
    frozen: usize,
    layers: usize,
    spectrum: usize,
}

/// OR Freeze
pub struct Freeze {
    ix: Ix,
    engine: Engine,
    level: Smoother,
    dry: Smoother,
    /// Switch state of the last block
    switch: bool,
    mode: Mode,
    /// Time of the last press, and whether its hold was handled
    pressed: u64,
    hold_done: bool,
    hold: u64,
    fresh: bool,
}

impl Plugin for Freeze {
    const INFO: &'static PluginInfo = &FREEZE_INFO;

    fn new(config: &Config) -> Self {
        let i = |s: &str| FREEZE_INFO.port_index(s).unwrap_or(usize::MAX);
        let ix = Ix {
            freeze: i("freeze"),
            mode: i("mode"),
            attack: i("attack"),
            release: i("release"),
            layer: i("layer"),
            layer_decay: i("layer_decay"),
            texture: i("texture"),
            tone: i("tone"),
            level: i("level"),
            dry: i("dry"),
            frozen: i("frozen"),
            layers: i("layers"),
            spectrum: i("spectrum"),
        };
        let rate = config.sample_rate;
        let smoother = |i: usize| {
            let p = match FREEZE_INFO.ports.get(i).map(|p| p.kind) {
                Some(PortKind::Param(p)) => p,
                _ => Param::float(100.0, 0.0, 100.0),
            };
            Smoother::new(p.smoothing, rate as f32, p.default)
        };
        Self {
            ix,
            engine: Engine::new(rate),
            level: smoother(ix.level),
            dry: smoother(ix.dry),
            switch: false,
            mode: Mode::Momentary,
            pressed: 0,
            hold_done: true,
            hold: (HOLD_TO_RELEASE_S * rate).round() as u64,
            fresh: true,
        }
    }

    fn reset(&mut self) {
        self.engine.reset();
        self.fresh = true;
    }

    fn process(&mut self, ctx: &mut Context<'_>) {
        let ix = self.ix;
        let p = ctx.params;
        let switch = p.on(ix.freeze);
        let mode = Mode::from_value(p.int(ix.mode));
        let (level, dry) = (p.get(ix.level), p.get(ix.dry));
        self.engine.set_texture(0.01 * p.get(ix.texture));
        self.engine.set_tone(0.01 * p.get(ix.tone));
        if self.fresh {
            // The switch as the host left it is no press
            self.fresh = false;
            self.level.reset(level);
            self.dry.reset(dry);
            self.switch = switch;
            self.mode = mode;
            self.hold_done = true;
        } else {
            self.level.set_target(level);
            self.dry.set_target(dry);
        }
        if mode != self.mode {
            // A hold in progress is not a hold of the new mode
            self.mode = mode;
            self.hold_done = true;
        }

        let now = self.engine.now();
        if switch && !self.switch {
            self.engine.capture(p.get(ix.attack), p.on(ix.layer), p.get(ix.layer_decay));
            self.pressed = now;
            self.hold_done = false;
        }
        self.switch = switch;
        let release = p.get(ix.release);
        match mode {
            Mode::Momentary => {
                if !switch && self.engine.holding() {
                    self.engine.release_at(now, release);
                }
            }
            Mode::Latch => {
                let due = self.pressed + self.hold;
                if switch && !self.hold_done && due < now + ctx.frames as u64 {
                    self.hold_done = true;
                    self.engine.release_at(due.max(now), release);
                }
            }
        }

        if let (Some(input), Some(output)) = (ctx.inputs.first(), ctx.outputs.first_mut()) {
            for (x, y) in input.iter().zip(output.iter_mut()).take(ctx.frames) {
                let x = if x.is_finite() { *x } else { 0.0 };
                let frozen = self.engine.tick(x);
                *y = self.dry.next() / 100.0 * x + self.level.next() / 100.0 * frozen;
            }
        }

        ctx.meters.set(ix.frozen, self.engine.loudest());
        ctx.meters.set(ix.layers, self.engine.held() as f32);
        if ctx.streams.due(ix.spectrum) {
            let mut values = [0.0; SPECTRUM_BINS];
            self.engine.spectrum(&mut values);
            ctx.streams.send(ix.spectrum, (ctx.frames.max(1) - 1) as u32, 0.0, &values);
        }
    }
}
