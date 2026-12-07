//! CPU cost of OR Shimmer and OR Swell: `cargo bench -p orx-ambient`
//!
//! At 48 kHz in 32- and 128-frame blocks, with the low cut on and the
//! modulation active; the shimmer at each interval, the swell on All.

use orx_ambient::{Shimmer, Swell};
use orx_plugin::Plugin;

fn main() {
    let at = |info: &orx_plugin::PluginInfo, s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for block in [32, 128] {
        for (name, interval) in [("+12", 12.0), ("+7", 7.0), ("-12", -12.0)] {
            let info = Shimmer::INFO;
            let setup = [(at(info, "interval"), interval), (at(info, "shimmer"), 70.0), (at(info, "low_cut"), 120.0)];
            let r = orx_test::bench::run::<Shimmer>(48_000.0, block, &setup);
            println!("{:<16} {r}", format!("OR Shimmer {name}"));
        }
        let info = Swell::INFO;
        let setup = [(at(info, "swell"), 1.0), (at(info, "low_cut"), 120.0)];
        let r = orx_test::bench::run::<Swell>(48_000.0, block, &setup);
        println!("{:<16} {r}", "OR Swell");
    }
}
