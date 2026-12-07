//! CPU cost of OR Phaser: `cargo bench -p orx-phaser`
//!
//! Each mode at 48 kHz in 32- and 128-frame blocks (OpenRig's usual
//! period), the LFO at 0.5 Hz, depth 80 % and feedback 50 %. Both chains
//! always run (4 Script and 12 Modern stages), so every setting costs
//! about the same.

use orx_phaser::{Mono, Stereo};
use orx_plugin::Plugin;

fn run<P: Plugin>(label: &str) {
    let info = P::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, mode, stages) in [("script", 0.0, 4.0), ("modern-4", 1.0, 4.0), ("modern-12", 1.0, 12.0)] {
        let setup = [(at("mode"), mode), (at("stages"), stages), (at("depth"), 80.0), (at("feedback"), 50.0)];
        for block in [32, 128] {
            let r = orx_test::bench::run::<P>(48_000.0, block, &setup);
            println!("{label:<17} {name:<9} {r}");
        }
    }
}

fn main() {
    run::<Mono>("OR Phaser");
    run::<Stereo>("OR Phaser Stereo");
}
