//! Test-only bindings to the original C puzzle code (upstream
//! `third_party/puzzles-c`), used as a reference oracle: Rust tests call the
//! C implementation and the port with the same inputs and compare. Those
//! differential tests live in this crate's `tests/*_parity.rs`,
//! the modules of one test program, `tests/parity.rs`.
//!
//! Everything is behind the `oracle` feature, which compiles the C sources;
//! without it this crate is empty. See `docs/porting-plan.md` §6.

#[cfg(feature = "oracle")]
mod ffi;

// Everything public in `ffi` (the `C*` wrappers and `c_*` functions); the
// list is maintained in `ffi/mod.rs`.
#[cfg(feature = "oracle")]
pub use ffi::*;
