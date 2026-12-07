//! `or_chorus.so`, the binary of `or-chorus.lv2`. The Turtle files come
//! from `cargo xtask bundle`; the order here is the one of
//! `orx_suite::BUNDLES`.

orx_lv2::export_lv2!(orx_chorus::Mono, orx_chorus::Stereo);
