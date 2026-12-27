//! Limits of time depend on the computer. By default they are 20 times as long, so that they stop only what practically never ends:
//! a slow or busy computer, such as the ones GitHub lends, must not fail. GLASS_SPEED_TESTS=1 asks for the strict limits.
#![allow(dead_code)]
pub fn strict() -> bool { std::env::var_os("GLASS_SPEED_TESTS").is_some() }
pub fn slack() -> u32 { if strict() { 1 } else { 20 } }
