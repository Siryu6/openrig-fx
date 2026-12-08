//! CPU cost of OR Harmonizer: `cargo bench -p orx-harmonizer`
//!
//! At 48 kHz in 32- and 128-frame blocks: one voice and two (with their
//! delays), in both modes, and fixed intervals.

use orx_harmonizer::Harmonizer;
use orx_plugin::Plugin;

fn main() {
    let info = Harmonizer::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, mode) in [("tight", 0.0), ("quality", 1.0)] {
        for (voices, label) in [(1.0, "one voice"), (2.0, "two voices")] {
            let setup = [(at("mode"), mode), (at("voices"), voices), (at("v1_delay"), 12.0), (at("v2_delay"), 20.0)];
            for block in [32, 128] {
                let r = orx_test::bench::run::<Harmonizer>(48_000.0, block, &setup);
                println!("{:<22} {r}", format!("{name} {label}"));
            }
        }
    }
    let setup = [(at("scale"), 10.0), (at("voices"), 2.0)];
    let r = orx_test::bench::run::<Harmonizer>(48_000.0, 128, &setup);
    println!("{:<22} {r}", "fixed two voices");
}
