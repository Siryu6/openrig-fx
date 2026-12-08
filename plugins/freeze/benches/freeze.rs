//! CPU cost of OR Freeze: `cargo bench -p orx-freeze`
//!
//! At 48 kHz in 32- and 128-frame blocks (OpenRig's usual period): idle
//! (nothing held: the capture history and the levels only), one layer
//! held, and eight layers held with the most texture. A frame (one
//! inverse FFT of 4096 points and the bins of every layer) is
//! synthesised every 1024 samples, so the cost per frame is an average
//! over the frames; a press adds three analysis FFTs and up to three
//! frames, once.

use orx_freeze::Freeze;
use orx_plugin::Plugin;

fn main() {
    let info = Freeze::INFO;
    let at = |s: &str| info.port_index(s).unwrap_or(usize::MAX);
    for (name, presses, setup) in [
        ("idle", 0, vec![]),
        ("1 layer", 1, vec![]),
        ("8 layers", 8, vec![(at("mode"), 1.0), (at("texture"), 100.0), (at("layer_decay"), 0.0)]),
    ] {
        for block in [32, 128] {
            // Presses 6000 samples apart, after the history has filled
            let every = 6_000 / block;
            let r = orx_test::bench::run_with::<Freeze>(48_000.0, block, &setup, |r, k| {
                let press = k / every;
                if k % every == 0 && (1..=presses).contains(&press) {
                    r.set_param(at("freeze"), 1.0);
                } else if k % every == every / 2 && presses > 1 {
                    r.set_param(at("freeze"), 0.0);
                }
            });
            println!("OR Freeze {name:<8} {r}");
        }
    }
}
