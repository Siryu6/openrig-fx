//! CPU cost of OR Rotary: `cargo bench -p orx-rotary`
//!
//! At 48 kHz in 32- and 128-frame blocks (OpenRig's usual period): slow
//! and clean without the cabinet (the rotors and the microphones alone),
//! the defaults, and fast with the drive and the cabinet up.

use orx_plugin::Plugin;
use orx_rotary::Rotary;

fn main() {
    let info = Rotary::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    let setups: [(&str, Vec<(usize, f32)>); 3] = [
        ("dry", vec![(at("cabinet"), 0.0)]),
        ("default", vec![]),
        ("driven", vec![(at("fast"), 1.0), (at("drive"), 70.0), (at("cabinet"), 80.0)]),
    ];
    for (name, setup) in &setups {
        for block in [32, 128] {
            let r = orx_test::bench::run::<Rotary>(48_000.0, block, setup);
            println!("OR Rotary {name:<8} {r}");
        }
    }
}
