//! CPU cost of OR Vibe: `cargo bench -p orx-vibe`
//!
//! Each mode at 48 kHz in 32- and 128-frame blocks (OpenRig's usual
//! period), speed 1.5 Hz and intensity 80 %. The lamp runs once for both
//! channels of the stereo version.

use orx_plugin::Plugin;
use orx_vibe::{Mono, Stereo};

fn run<P: Plugin>(label: &str) {
    let info = P::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, mode) in [("chorus", 0.0), ("vibrato", 1.0)] {
        let setup = [(at("mode"), mode), (at("intensity"), 80.0)];
        for block in [32, 128] {
            let r = orx_test::bench::run::<P>(48_000.0, block, &setup);
            println!("{label:<15} {name:<8} {r}");
        }
    }
}

fn main() {
    run::<Mono>("OR Vibe");
    run::<Stereo>("OR Vibe Stereo");
}
