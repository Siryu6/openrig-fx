//! CPU cost of OR Wah: `cargo bench -p orx-wah`
//!
//! Each voicing at 48 kHz in 32- and 128-frame blocks (OpenRig's usual
//! period). The filter's centre, Q and level are computed every sample
//! whether the pedal moves or not, so the cost does not depend on it.

use orx_plugin::Plugin;
use orx_wah::Wah;

fn main() {
    let info = Wah::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, voicing) in [("vintage", 0.0), ("modern", 1.0)] {
        let setup = [(at("voicing"), voicing), (at("pedal"), 60.0)];
        for block in [32, 128] {
            let r = orx_test::bench::run::<Wah>(48_000.0, block, &setup);
            println!("OR Wah {name:<8} {r}");
        }
    }
}
