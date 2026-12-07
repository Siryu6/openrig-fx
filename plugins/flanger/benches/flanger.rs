//! CPU cost of OR Flanger: `cargo bench -p orx-flanger`
//!
//! Each mode at 48 kHz in 32- and 128-frame blocks (OpenRig's usual
//! period), the LFO at 0.25 Hz, depth 80 % and regeneration 70 %. Both
//! voicings always run, so the two modes cost about the same.

use orx_flanger::{Mono, Stereo};
use orx_plugin::Plugin;

fn run<P: Plugin>(label: &str) {
    let info = P::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, mode) in [("bbd", 0.0), ("tz", 1.0)] {
        let setup = [(at("mode"), mode), (at("depth"), 80.0), (at("feedback"), 70.0)];
        for block in [32, 128] {
            let r = orx_test::bench::run::<P>(48_000.0, block, &setup);
            println!("{label:<18} {name:<4} {r}");
        }
    }
}

fn main() {
    run::<Mono>("OR Flanger");
    run::<Stereo>("OR Flanger Stereo");
}
