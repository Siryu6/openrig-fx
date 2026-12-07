//! CPU cost of OR Octaver: `cargo bench -p orx-octaver`
//!
//! At 48 kHz in 32- and 128-frame blocks, both modes, every octave up.

use orx_octaver::Octaver;
use orx_plugin::Plugin;

fn main() {
    let info = Octaver::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, mode) in [("analog", 0.0), ("poly", 1.0)] {
        let setup = [(at("mode"), mode), (at("sub1"), 70.0), (at("sub2"), 50.0), (at("up"), 50.0)];
        for block in [32, 128] {
            let r = orx_test::bench::run::<Octaver>(48_000.0, block, &setup);
            println!("{name:<16} {r}");
        }
    }
}
