//! CPU cost of OR Spring: `cargo bench -p orx-spring`
//!
//! At 48 kHz in 32- and 128-frame blocks, with one and three springs and
//! the filters on, so every path is measured.

use orx_plugin::Plugin;
use orx_spring::Spring;

fn main() {
    let info = Spring::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for springs in [1.0, 3.0] {
        let setup = [(at("decay"), 3.0), (at("springs"), springs), (at("low_cut"), 120.0), (at("high_cut"), 8000.0)];
        for block in [32, 128] {
            let r = orx_test::bench::run::<Spring>(48_000.0, block, &setup);
            println!("{:<16} {r}", format!("OR Spring ({springs})"));
        }
    }
}
