//! Differential tests: the Rust `grid` against C's `grid.c` and the generators of the
//! Penrose, hat and spectre tilings.
//!
//! For each grid we compare all faces, edges and dots, everything that connects them and
//! its order, because generators and solvers depend on it.

use c_oracle::{
    CGrid, CRandom, c_grid_new_desc, c_grid_size, c_grid_validate_desc, c_grid_validate_params,
};
use proptest::prelude::*;
use puzzles_core::grid::{EdgeId, FaceId, Grid, Tiling};
use puzzles_core::random::RandomState;

/// The tilings that need a random description.
const APERIODIC: [Tiling; 4] = [
    Tiling::PenroseP2,
    Tiling::PenroseP3,
    Tiling::Hats,
    Tiling::Spectres,
];

/// C's number for a tiling.
fn kind(tiling: Tiling) -> u32 {
    let index = Tiling::ALL.iter().position(|&t| t == tiling);
    u32::try_from(index.expect("in the list")).expect("small")
}

/// The numbers of `CGrid::dump`, for a Rust grid.
fn dump(grid: &Grid) -> Vec<i32> {
    let int = |n: usize| i32::try_from(n).expect("small");
    let outside = |face: &Option<FaceId>| face.map_or(-1, |face| int(face.index()));
    let bounds = grid.bounds();
    let mut out = vec![
        int(grid.faces().len()),
        int(grid.edges().len()),
        int(grid.dots().len()),
        grid.tile_size(),
        bounds.left,
        bounds.top,
        bounds.right,
        bounds.bottom,
    ];
    for face in grid.faces() {
        out.push(int(face.dots.len()));
        out.extend(face.dots.iter().map(|dot| int(dot.index())));
        out.extend(face.edges.iter().map(|edge| int(edge.index())));
    }
    for edge in grid.edges() {
        out.extend(edge.dots.iter().map(|dot| int(dot.index())));
        out.extend(edge.faces.iter().map(outside));
    }
    for dot in grid.dots() {
        out.extend([dot.x, dot.y, int(dot.edges.len())]);
        out.extend(dot.edges.iter().map(|edge| int(edge.index())));
        out.extend(dot.faces.iter().map(outside));
    }
    out
}

/// Makes a grid in both, and compares them.
///
/// `None` if no tile of an aperiodic tiling fits. C aborts on some of these grids.
fn compare_grids(tiling: Tiling, w: i32, h: i32, desc: Option<&str>) -> Option<(Grid, CGrid)> {
    let name = format!("{tiling:?} {w}x{h} {desc:?}");
    let rust = Grid::new(tiling, w, h, desc).unwrap_or_else(|e| panic!("{name}: {e}"));
    if rust.faces().is_empty() && APERIODIC.contains(&tiling) {
        assert!(w.min(h) < 6, "{name}: empty");
        return None;
    }
    let c = CGrid::new(kind(tiling), w, h, desc);
    let (ours, theirs) = (dump(&rust), c.dump());
    assert_eq!(ours[..8], theirs[..8], "{name}: counts and bounds");
    let different = ours.iter().zip(theirs).position(|(a, b)| a != b);
    assert_eq!(different, None, "{name}: first difference");
    assert_eq!(ours.len(), theirs.len(), "{name}: lengths");
    Some((rust, c))
}

/// Makes a description in both, and compares them and the generators afterwards.
fn compare_descs(tiling: Tiling, w: i32, h: i32, seed: &[u8]) -> Option<String> {
    let (mut rust_rng, mut c_rng) = (RandomState::new(seed), CRandom::new(seed));
    let rust = tiling.new_desc(w, h, &mut rust_rng).expect("valid size");
    let c = c_grid_new_desc(kind(tiling), w, h, &mut c_rng);
    assert_eq!(rust, c, "{tiling:?} {w}x{h} {seed:?}");
    assert_eq!(
        rust_rng.encode(),
        c_rng.encode(),
        "{tiling:?} {w}x{h} {seed:?}"
    );
    rust
}

/// Compares whether both accept a description, and their messages.
fn compare_validation(tiling: Tiling, w: i32, h: i32, desc: Option<&str>) -> bool {
    let rust = tiling.validate_desc(w, h, desc).map_err(|e| e.to_string());
    if desc.is_some_and(|desc| desc.len() < 2)
        && matches!(
            tiling,
            Tiling::PenroseP2 | Tiling::PenroseP3 | Tiling::Spectres
        )
    {
        // C aborts.
        assert!(rust.is_err());
        return false;
    }
    let c = c_grid_validate_desc(kind(tiling), w, h, desc);
    assert_eq!(rust.clone().err(), c, "{tiling:?} {w}x{h} {desc:?}");
    rust.is_ok()
}

/// Every size up to 12 x 12 of the tilings that repeat.
#[test]
fn all_small_periodic_grids_match_c() {
    for tiling in Tiling::ALL
        .into_iter()
        .filter(|tiling| !APERIODIC.contains(tiling))
    {
        for w in 1..=12 {
            for h in 1..=12 {
                compare_grids(tiling, w, h, None);
                let desc = compare_descs(tiling, w, h, b"unused");
                assert_eq!(desc.is_some(), tiling == Tiling::Triangular);
                if desc.is_some() {
                    compare_grids(tiling, w, h, desc.as_deref());
                }
            }
        }
    }
}

/// The largest sizes that Loopy suggests, and more. Also those whose numbers are in the
/// tests of `puzzles-core`.
#[test]
fn large_grids_match_c() {
    for tiling in Tiling::ALL {
        for (w, h, seed) in [(25, 30, "large"), (31, 8, "large"), (10, 10, "12345")] {
            let desc = compare_descs(tiling, w, h, seed.as_bytes());
            compare_grids(tiling, w, h, desc.as_deref());
        }
    }
}

#[test]
fn small_aperiodic_grids_match_c() {
    for tiling in APERIODIC {
        let mut made = 0;
        for w in 1..=6 {
            for h in 1..=6 {
                for seed in 0..12_u8 {
                    let desc = compare_descs(tiling, w, h, &[seed]);
                    assert!(compare_validation(tiling, w, h, desc.as_deref()));
                    made += usize::from(compare_grids(tiling, w, h, desc.as_deref()).is_some());
                }
            }
        }
        assert!(made > 100, "only {made} grids of {tiling:?} had faces");
    }
}

#[test]
fn incentres_and_nearest_edges_match_c() {
    for tiling in Tiling::ALL {
        let desc = compare_descs(tiling, 5, 5, b"incentres");
        let (rust, mut c) = compare_grids(tiling, 5, 5, desc.as_deref()).expect("not empty");
        for face in 0..rust.faces().len() {
            let ours = rust.incentre(FaceId::new(face));
            let (x, y, radius) = c.incentre(face);
            assert_eq!((ours.x, ours.y), (x, y), "{tiling:?} face {face}");
            assert_eq!(
                ours.radius.to_bits(),
                radius.to_bits(),
                "{tiling:?} face {face}"
            );
        }
        let bounds = rust.bounds();
        for x in (bounds.left - 30..bounds.right + 30).step_by(3) {
            for y in (bounds.top - 30..bounds.bottom + 30).step_by(3) {
                let ours = rust.nearest_edge(x, y).map(EdgeId::index);
                assert_eq!(ours, c.nearest_edge(x, y), "{tiling:?} at {x},{y}");
            }
        }
    }
}

/// Around each limit, where the first size is refused.
#[test]
fn sizes_match_c() {
    let compare = |tiling: Tiling, w: i32, h: i32| {
        let ours = tiling.validate_size(w, h).map_err(|e| e.to_string());
        let theirs = c_grid_validate_params(kind(tiling), w, h);
        assert_eq!(ours.clone().err(), theirs, "{tiling:?} {w}x{h}");
        ours.is_ok()
    };
    for tiling in Tiling::ALL {
        for (w, h) in [(0, 5), (5, 0), (-1, 5), (5, -1), (i32::MIN, i32::MIN)] {
            assert!(!compare(tiling, w, h));
        }
        for across in [1, 2, 3, 7, 100, 4001, 20_000, 1 << 20] {
            for is_wide in [false, true] {
                let size = |n: i32| if is_wide { (n, across) } else { (across, n) };
                let is_valid = |n: i32| {
                    let (w, h) = size(n);
                    tiling.validate_size(w, h).is_ok()
                };
                // The largest valid length, by halving.
                let (mut low, mut high) = (0, i32::MAX);
                while high - low > 1 {
                    let middle = low + (high - low) / 2;
                    if is_valid(middle) {
                        low = middle;
                    } else {
                        high = middle;
                    }
                }
                for n in low.saturating_sub(3).max(1)..=low.saturating_add(4) {
                    let (w, h) = size(n);
                    compare(tiling, w, h);
                }
            }
        }
        for w in 1..=40 {
            for h in 1..=40 {
                assert!(compare(tiling, w, h));
                let ours = tiling.size(w, h);
                let ours = (ours.tile_size, ours.width, ours.height);
                assert_eq!(ours, c_grid_size(kind(tiling), w, h), "{tiling:?} {w}x{h}");
            }
        }
    }
}

/// Descriptions of old versions, whose patches are often empty.
#[test]
fn legacy_penrose_grids_match_c() {
    let mut rng = RandomState::new(b"legacy");
    let mut made = 0;
    for tiling in [Tiling::PenroseP2, Tiling::PenroseP3] {
        for round in 0..60_i32 {
            let (w, h) = (3 + round % 6, 3 + round / 10);
            let reach = 400 * w.max(h) as u32;
            let mut offset = || rng.upto(2 * reach) as i32 - reach as i32;
            let (x, y) = (offset(), offset());
            let desc = format!("G{x},{y},{}", 36 * rng.upto(11));
            if compare_validation(tiling, w, h, Some(&desc)) {
                compare_grids(tiling, w, h, Some(&desc));
                made += 1;
            }
        }
        for desc in [
            "G", "G1", "G1,", "G1,2", "G1,2,", "G1,2,x", "G1,2,35", "G0,0,-36",
        ] {
            assert!(!compare_validation(tiling, 3, 3, Some(desc)));
        }
        for desc in ["G 1, 2, 36x", "G+1,-2,0036", "G4294967297,2,0"] {
            compare_validation(tiling, 3, 3, Some(desc));
        }
    }
    assert!(made > 40, "only {made} valid descriptions");
}

#[test]
fn wrong_descriptions_match_c() {
    let descs = [
        "",
        "0",
        "1",
        "00",
        "A",
        "x",
        "0A",
        "00A",
        "03A",
        "00AB",
        "00AC",
        "00AU",
        "00XY",
        "00CX",
        "x0A",
        "0,0,0,H",
        "0,0,H",
        "0,0,0H",
        "0,0,0,",
        "0,0,0,X",
        "8,0,0,H",
        "0,4,0,H",
        "0,0,13,H",
        "0,1,3,H",
        "0,0,000,H",
        "0,0,0,Hx",
        "0,0,99,H",
        "0,-1,0,H",
        ",0,0,H",
        "00G",
        "02G",
        "01G",
        "B1G",
        "C1G",
        "0G",
        "0Z",
        "00Z",
        "078G",
        "077G",
        "077D",
        "01D",
        "0xG",
        "00é",
        "é0G",
        "é",
    ];
    for tiling in Tiling::ALL {
        compare_validation(tiling, 4, 4, None);
        for desc in descs {
            compare_validation(tiling, 4, 4, Some(desc));
        }
    }
}

proptest! {
    /// Random sizes and seeds, and what happens to a description if a few of its
    /// characters change.
    #[test]
    fn random_aperiodic_grids_match_c(
        tiling in proptest::sample::select(APERIODIC.to_vec()),
        (w, h) in (1..=12_i32, 1..=12_i32),
        seed in proptest::collection::vec(any::<u8>(), 0..8),
        changes in proptest::collection::vec((any::<proptest::sample::Index>(), any::<proptest::sample::Index>()), 0..4),
    ) {
        let desc = compare_descs(tiling, w, h, &seed).expect("has a description");
        compare_grids(tiling, w, h, Some(&desc));

        let letters = b"0123456789,ABCDGHJLPFSTUVXY";
        let mut changed = desc.into_bytes();
        for (at, to) in changes {
            let at = at.index(changed.len());
            changed[at] = letters[to.index(letters.len())];
        }
        let changed = String::from_utf8(changed).expect("ASCII");
        if !changed.starts_with('G') && compare_validation(tiling, w, h, Some(&changed)) {
            // C aborts or hangs on what is an error here.
            if Grid::new(tiling, w, h, Some(&changed)).is_ok() {
                compare_grids(tiling, w, h, Some(&changed));
            }
        }
    }
}
