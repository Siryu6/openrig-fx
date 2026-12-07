//! CPU cost of OR Chorus: `cargo bench -p orx-chorus`
//!
//! Each mode at 48 kHz in 32- and 128-frame blocks (OpenRig's usual
//! period), the LFO at 0.8 Hz and depth 80 %. Both voicings always run,
//! so the two modes cost about the same.

use orx_chorus::{Mono, Stereo};
use orx_plugin::Plugin;

fn run<P: Plugin>(label: &str) {
    let info = P::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, mode) in [("bbd", 0.0), ("clean", 1.0)] {
        let setup = [(at("mode"), mode), (at("depth"), 80.0), (at("noise"), 1.0)];
        for block in [32, 128] {
            let r = orx_test::bench::run::<P>(48_000.0, block, &setup);
            println!("{label:<16} {name:<6} {r}");
        }
    }
}

fn main() {
    run::<Mono>("OR Chorus");
    run::<Stereo>("OR Chorus Stereo");
}
