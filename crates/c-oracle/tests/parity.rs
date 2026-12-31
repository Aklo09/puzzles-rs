//! The differential tests, Rust against C, as one test program: each file
//! next to this one is a module here, `common` is the driver they share.
//!
//! One program links the C code and the ports once instead of once per
//! file, and runs the tests of all games side by side. A new test file
//! needs a `mod` line below. `cargo test -p c-oracle --features oracle
//! flip_parity` runs one file's tests.

mod common;

mod blackbox_parity;
mod bridges_parity;
mod cli_parity;
mod collections_parity;
mod corpus_parity;
mod cube_parity;
mod divvy_parity;
mod dominosa_parity;
mod drawing_parity;
mod dsf_parity;
mod fifteen_parity;
mod filling_parity;
mod findloop_parity;
mod flip_parity;
mod flood_parity;
mod galaxies_parity;
mod grid_parity;
mod guess_parity;
mod inertia_parity;
mod keen_parity;
mod latin_parity;
mod laydomino_parity;
mod lightup_parity;
mod loopgen_parity;
mod loopy_parity;
mod magnets_parity;
mod map_parity;
mod matching_parity;
mod midend_parity;
mod misc_parity;
mod mosaic_parity;
mod net_parity;
mod netslide_parity;
mod nullgame_parity;
mod palisade_parity;
mod pattern_parity;
mod pearl_parity;
mod pegs_parity;
mod random;
mod random_parity;
mod range_parity;
mod rect_parity;
mod samegame_parity;
mod signpost_parity;
mod singles_parity;
mod sixteen_parity;
mod slant_parity;
mod solo_parity;
mod tents_parity;
mod theme_parity;
mod todo_queue_parity;
mod towers_parity;
mod tracks_parity;
mod twiddle_parity;
mod undead_parity;
mod unequal_parity;
mod unruly_parity;
mod untangle_parity;

/// A test file without a `mod` line above would be left out silently.
#[test]
fn every_test_file_is_a_module() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let modules = include_str!("parity.rs");
    for entry in std::fs::read_dir(dir).expect("the tests folder") {
        let path = entry.expect("a folder entry").path();
        let name = path.file_stem().expect("a name").to_string_lossy();
        if path.extension().is_some_and(|e| e == "rs") && name != "parity" {
            let line = format!("mod {name};");
            assert!(modules.lines().any(|l| l == line), "no `{line}`");
        }
    }
}
