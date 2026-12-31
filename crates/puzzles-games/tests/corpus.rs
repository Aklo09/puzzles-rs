//! The golden corpus (`docs/porting-plan.md` §6.2): for every preset of
//! every game and seeds 0 to 9, the puzzle generated from `params#seed`
//! (non-interactively, as C's batch mode), its aux data, the solver's
//! move from the start, and the start as text.
//!
//! The snapshots (`snapshots/corpus__<game>.snap`) are C's output:
//! `c-oracle/tests/corpus_parity.rs` builds the same text from the C code
//! and fails unless the checked-in snapshot equals it. So this test needs
//! no C compiler, yet checks generation against C on every OS. Accept a
//! new snapshot with `cargo insta test --review`, then run the oracle
//! test.

use std::fmt::Write as _;

use puzzles_core::game::{Game, GameCtx};
use puzzles_core::random::RandomState;

/// Seeds per preset.
const SEEDS: u32 = 10;

fn corpus<G: Game>() -> String {
    let mut out = String::new();
    for (_, params) in G::presets().presets() {
        let encoded = G::encode_params(params, true);
        for seed in 0..SEEDS {
            let new = G::new_desc(
                params,
                &mut RandomState::new(seed.to_string().as_bytes()),
                false,
            );
            let state = G::new_game(&mut GameCtx::new(), params, &new.desc);
            let solve = match G::solve(&state, &state, new.aux.as_deref()) {
                Ok(mv) => {
                    let mut s = String::new();
                    G::encode_move(&mv, &mut s);
                    s
                }
                Err(e) => format!("error: {e}"),
            };
            let _ = writeln!(out, "{encoded}#{seed}");
            let _ = writeln!(out, "desc: {}", new.desc);
            let _ = writeln!(out, "aux: {}", new.aux.as_deref().unwrap_or("-"));
            let _ = writeln!(out, "solve: {solve}");
            match G::can_format_as_text_now(params)
                .then(|| G::text_format(&state))
                .flatten()
            {
                Some(text) => {
                    out += "text:\n";
                    for line in text.lines() {
                        let _ = writeln!(out, "  {line}");
                    }
                }
                None => out += "text: -\n",
            }
        }
    }
    out
}

#[cfg(feature = "blackbox")]
#[test]
fn blackbox() {
    insta::assert_snapshot!("blackbox", corpus::<puzzles_games::blackbox::BlackBox>());
}

#[cfg(feature = "bridges")]
#[test]
fn bridges() {
    insta::assert_snapshot!("bridges", corpus::<puzzles_games::bridges::Bridges>());
}

#[cfg(feature = "cube")]
#[test]
fn cube() {
    insta::assert_snapshot!("cube", corpus::<puzzles_games::cube::Cube>());
}

#[cfg(feature = "dominosa")]
#[test]
fn dominosa() {
    insta::assert_snapshot!("dominosa", corpus::<puzzles_games::dominosa::Dominosa>());
}

#[cfg(feature = "fifteen")]
#[test]
fn fifteen() {
    insta::assert_snapshot!("fifteen", corpus::<puzzles_games::fifteen::Fifteen>());
}

#[cfg(feature = "filling")]
#[test]
fn filling() {
    insta::assert_snapshot!("filling", corpus::<puzzles_games::filling::Filling>());
}

#[cfg(feature = "flip")]
#[test]
fn flip() {
    insta::assert_snapshot!("flip", corpus::<puzzles_games::flip::Flip>());
}

#[cfg(feature = "flood")]
#[test]
fn flood() {
    insta::assert_snapshot!("flood", corpus::<puzzles_games::flood::Flood>());
}

#[cfg(feature = "galaxies")]
#[test]
fn galaxies() {
    insta::assert_snapshot!("galaxies", corpus::<puzzles_games::galaxies::Galaxies>());
}

#[cfg(feature = "guess")]
#[test]
fn guess() {
    insta::assert_snapshot!("guess", corpus::<puzzles_games::guess::Guess>());
}

#[cfg(feature = "inertia")]
#[test]
fn inertia() {
    insta::assert_snapshot!("inertia", corpus::<puzzles_games::inertia::Inertia>());
}

#[cfg(feature = "keen")]
#[test]
fn keen() {
    insta::assert_snapshot!("keen", corpus::<puzzles_games::keen::Keen>());
}

#[cfg(feature = "lightup")]
#[test]
fn lightup() {
    insta::assert_snapshot!("lightup", corpus::<puzzles_games::lightup::LightUp>());
}

#[cfg(feature = "loopy")]
#[test]
fn loopy() {
    insta::assert_snapshot!("loopy", corpus::<puzzles_games::loopy::Loopy>());
}

#[cfg(feature = "magnets")]
#[test]
fn magnets() {
    insta::assert_snapshot!("magnets", corpus::<puzzles_games::magnets::Magnets>());
}

#[cfg(feature = "map")]
#[test]
fn map() {
    insta::assert_snapshot!("map", corpus::<puzzles_games::map::Map>());
}

#[cfg(feature = "mosaic")]
#[test]
fn mosaic() {
    insta::assert_snapshot!("mosaic", corpus::<puzzles_games::mosaic::Mosaic>());
}

#[cfg(feature = "net")]
#[test]
fn net() {
    insta::assert_snapshot!("net", corpus::<puzzles_games::net::Net>());
}

#[cfg(feature = "netslide")]
#[test]
fn netslide() {
    insta::assert_snapshot!("netslide", corpus::<puzzles_games::netslide::Netslide>());
}

#[cfg(feature = "palisade")]
#[test]
fn palisade() {
    insta::assert_snapshot!("palisade", corpus::<puzzles_games::palisade::Palisade>());
}

#[cfg(feature = "pattern")]
#[test]
fn pattern() {
    insta::assert_snapshot!("pattern", corpus::<puzzles_games::pattern::Pattern>());
}

#[cfg(feature = "pearl")]
#[test]
fn pearl() {
    insta::assert_snapshot!("pearl", corpus::<puzzles_games::pearl::Pearl>());
}

#[cfg(feature = "pegs")]
#[test]
fn pegs() {
    insta::assert_snapshot!("pegs", corpus::<puzzles_games::pegs::Pegs>());
}

#[cfg(feature = "range")]
#[test]
fn range() {
    insta::assert_snapshot!("range", corpus::<puzzles_games::range::Range>());
}

#[cfg(feature = "rect")]
#[test]
fn rect() {
    insta::assert_snapshot!("rect", corpus::<puzzles_games::rect::Rectangles>());
}

#[cfg(feature = "samegame")]
#[test]
fn samegame() {
    insta::assert_snapshot!("samegame", corpus::<puzzles_games::samegame::SameGame>());
}

#[cfg(feature = "signpost")]
#[test]
fn signpost() {
    insta::assert_snapshot!("signpost", corpus::<puzzles_games::signpost::Signpost>());
}

#[cfg(feature = "singles")]
#[test]
fn singles() {
    insta::assert_snapshot!("singles", corpus::<puzzles_games::singles::Singles>());
}

#[cfg(feature = "sixteen")]
#[test]
fn sixteen() {
    insta::assert_snapshot!("sixteen", corpus::<puzzles_games::sixteen::Sixteen>());
}

#[cfg(feature = "slant")]
#[test]
fn slant() {
    insta::assert_snapshot!("slant", corpus::<puzzles_games::slant::Slant>());
}

#[cfg(feature = "solo")]
#[test]
fn solo() {
    insta::assert_snapshot!("solo", corpus::<puzzles_games::solo::Solo>());
}

#[cfg(feature = "tents")]
#[test]
fn tents() {
    insta::assert_snapshot!("tents", corpus::<puzzles_games::tents::Tents>());
}

#[cfg(feature = "towers")]
#[test]
fn towers() {
    insta::assert_snapshot!("towers", corpus::<puzzles_games::towers::Towers>());
}

#[cfg(feature = "tracks")]
#[test]
fn tracks() {
    insta::assert_snapshot!("tracks", corpus::<puzzles_games::tracks::Tracks>());
}

#[cfg(feature = "twiddle")]
#[test]
fn twiddle() {
    insta::assert_snapshot!("twiddle", corpus::<puzzles_games::twiddle::Twiddle>());
}

#[cfg(feature = "undead")]
#[test]
fn undead() {
    insta::assert_snapshot!("undead", corpus::<puzzles_games::undead::Undead>());
}

#[cfg(feature = "untangle")]
#[test]
fn untangle() {
    insta::assert_snapshot!("untangle", corpus::<puzzles_games::untangle::Untangle>());
}

#[cfg(feature = "unequal")]
#[test]
fn unequal() {
    insta::assert_snapshot!("unequal", corpus::<puzzles_games::unequal::Unequal>());
}

#[cfg(feature = "unruly")]
#[test]
fn unruly() {
    insta::assert_snapshot!("unruly", corpus::<puzzles_games::unruly::Unruly>());
}
