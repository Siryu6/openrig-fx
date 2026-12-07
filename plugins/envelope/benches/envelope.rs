//! CPU cost of OR Envelope Filter: `cargo bench -p orx-envelope`
//!
//! Each filter type at 48 kHz in 32- and 128-frame blocks (OpenRig's
//! usual period). The follower and the filter run every sample whatever
//! the playing, so the cost does not depend on the input.

use orx_envelope::EnvelopeFilter;
use orx_plugin::Plugin;

fn main() {
    let info = EnvelopeFilter::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, kind) in [("low pass", 0.0), ("band pass", 1.0)] {
        let setup = [(at("type"), kind)];
        for block in [32, 128] {
            let r = orx_test::bench::run::<EnvelopeFilter>(48_000.0, block, &setup);
            println!("OR Envelope Filter {name:<9} {r}");
        }
    }
}
