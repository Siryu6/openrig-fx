//! `or_vibe.so`, the binary of `or-vibe.lv2`. The Turtle files come
//! from `cargo xtask bundle`; the order here is the one of
//! `orx_suite::BUNDLES`.

orx_lv2::export_lv2!(orx_vibe::Mono, orx_vibe::Stereo);
