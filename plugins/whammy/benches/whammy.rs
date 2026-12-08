//! CPU cost of OR Whammy: `cargo bench -p orx-whammy`
//!
//! At 48 kHz in 32- and 128-frame blocks: an octave up (one shifter),
//! two octaves up (two in series), both modes, the pedal half way.

use orx_plugin::Plugin;
use orx_whammy::Whammy;

fn main() {
    let info = Whammy::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, mode) in [("tight", 0.0), ("quality", 1.0)] {
        for toe in [12.0, 24.0, -12.0] {
            let setup = [(at("mode"), mode), (at("toe"), toe), (at("pedal"), 50.0)];
            for block in [32, 128] {
                let r = orx_test::bench::run::<Whammy>(48_000.0, block, &setup);
                println!("{:<16} {r}", format!("{name} {toe}"));
            }
        }
    }
}
