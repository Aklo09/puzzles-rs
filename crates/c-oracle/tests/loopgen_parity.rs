//! Differential tests: the Rust `loopgen` against C's `loopgen.c`.
//!
//! For each loop we compare the colours of all faces and the generator afterwards, and
//! with a bias function also every call of it.

use c_oracle::{CGrid, CRandom};
use proptest::prelude::*;
use puzzles_core::grid::{FaceId, Grid, Tiling};
use puzzles_core::loopgen::{Colour, generate_loop};
use puzzles_core::random::RandomState;

/// The numbers of C's `enum face_colour`.
fn numbers(colours: &[Colour]) -> Vec<u8> {
    let number = |colour: &Colour| match colour {
        Colour::White => 0,
        Colour::Grey => 1,
        Colour::Black => 2,
    };
    colours.iter().map(number).collect()
}

/// A rating that depends on all colours and has many ties, and what it was called with.
#[derive(Default, PartialEq, Eq, Debug)]
struct Rater {
    modulus: u32,
    calls: Vec<(usize, i32)>,
}

impl Rater {
    fn rate(&mut self, colours: &[u8], face: usize) -> i32 {
        let sum = colours.iter().fold(face as u32, |sum, &colour| {
            sum.wrapping_mul(31).wrapping_add(colour.into())
        });
        // Also below 0.
        let score = (sum % self.modulus) as i32 - self.modulus as i32 / 2;
        self.calls.push((face, score));
        score
    }
}

/// Makes loops in both from one seed, with and without a bias function. Returns whether the
/// grid was large enough.
///
/// C never returns or aborts if the grid has separate parts. Only the grids of
/// Cairo pentagons with one row or column do.
fn compare_loops(tiling: Tiling, w: i32, h: i32, seed: &[u8], modulus: u32) -> bool {
    if tiling == Tiling::Cairo && w.min(h) == 1 {
        return false;
    }
    let name = format!("{tiling:?} {w}x{h} {seed:?} {modulus}");
    let (mut rust_rng, mut c_rng) = (RandomState::new(seed), CRandom::new(seed));
    let desc = tiling.new_desc(w, h, &mut rust_rng).expect("valid size");
    let rust = Grid::new(tiling, w, h, desc.as_deref()).expect("valid description");
    if rust.faces().len() < 2 {
        return false;
    }
    let kind = Tiling::ALL.iter().position(|&t| t == tiling);
    let kind = u32::try_from(kind.expect("in the list")).expect("small");
    let c_desc = c_oracle::c_grid_new_desc(kind, w, h, &mut c_rng);
    let c = CGrid::new(kind, w, h, c_desc.as_deref());

    for round in 0..3 {
        let ours = numbers(&generate_loop(&rust, &mut rust_rng, None));
        assert!(!ours.contains(&1), "{name} {round}: grey faces");
        assert_eq!(ours, c.generate_loop(&mut c_rng, None), "{name} {round}");
        assert_eq!(rust_rng.encode(), c_rng.encode(), "{name} {round}");
    }

    let [mut ours, mut theirs] = [0; 2].map(|_| Rater {
        modulus,
        ..Rater::default()
    });
    let mut rate = |colours: &[Colour], face: FaceId| ours.rate(&numbers(colours), face.index());
    let rust = numbers(&generate_loop(&rust, &mut rust_rng, Some(&mut rate)));
    let mut rate = |colours: &[u8], face: usize| theirs.rate(colours, face);
    let c = c.generate_loop(&mut c_rng, Some(&mut rate));
    assert_eq!(rust, c, "{name} with bias");
    assert_ne!(ours.calls, []);
    assert!(ours == theirs, "{name}: calls of the bias function");
    assert_eq!(rust_rng.encode(), c_rng.encode(), "{name} with bias");
    true
}

#[test]
fn small_grids_match_c() {
    let mut made = 0;
    for tiling in Tiling::ALL {
        for w in 1..=5 {
            for h in 1..=5 {
                for seed in 0..4_u8 {
                    made += usize::from(compare_loops(tiling, w, h, &[seed], 7));
                }
            }
        }
    }
    assert!(made > 1500, "only {made} grids were large enough");
}

/// About the largest sizes that Loopy and Pearl suggest.
#[test]
fn large_grids_match_c() {
    for tiling in Tiling::ALL {
        assert!(compare_loops(tiling, 12, 10, b"large", 100));
    }
    assert!(compare_loops(Tiling::Square, 30, 25, b"large", 3));
}

proptest! {
    #[test]
    fn random_grids_match_c(
        tiling in proptest::sample::select(Tiling::ALL.to_vec()),
        (w, h) in (1..=9_i32, 1..=9_i32),
        seed in proptest::collection::vec(any::<u8>(), 0..8),
        modulus in 1..1000_u32,
    ) {
        compare_loops(tiling, w, h, &seed, modulus);
    }
}
