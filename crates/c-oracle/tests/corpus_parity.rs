//! The golden corpus is C's: the snapshots `puzzles-games` checks itself
//! against (`puzzles-games/tests/snapshots/corpus__<game>.snap`) must
//! equal the same corpus built from the C code (see
//! `puzzles-games/tests/corpus.rs` for the format).

use std::fmt::Write as _;

use c_oracle::{CGame, CSession};

/// Seeds per preset, as in `puzzles-games/tests/corpus.rs`.
const SEEDS: u32 = 10;

fn c_corpus(game: CGame) -> String {
    let mut out = String::new();
    // Entries without parameters are submenus.
    let presets = game.presets().into_iter().map(|(_, encoded)| encoded);
    for encoded in presets.filter(|encoded| !encoded.is_empty()) {
        for seed in 0..SEEDS {
            let (desc, aux) = game.new_desc(&encoded, seed.to_string().as_bytes(), false);
            let mut session = CSession::new(game, &encoded, &desc, 48);
            let solve = match session.solve(aux.as_deref()) {
                Ok(mv) => mv,
                Err(e) => format!("error: {e}"),
            };
            let _ = writeln!(out, "{encoded}#{seed}");
            let _ = writeln!(out, "desc: {desc}");
            let _ = writeln!(out, "aux: {}", aux.as_deref().unwrap_or("-"));
            let _ = writeln!(out, "solve: {solve}");
            match session.text_format() {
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

/// A snapshot's content, after insta's header.
fn snapshot(name: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
        "../puzzles-games/tests/snapshots/corpus__{name}.snap"
    ));
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n");
    let body = text
        .splitn(3, "---\n")
        .nth(2)
        .unwrap_or_else(|| panic!("{}: no insta header", path.display()));
    body.to_owned()
}

fn check(name: &str, game: CGame) {
    assert_eq!(
        snapshot(name).trim_end(),
        c_corpus(game).trim_end(),
        "the {name} corpus snapshot isn't C's"
    );
}

#[test]
fn blackbox_corpus_is_cs() {
    check("blackbox", CGame::blackbox());
}

#[test]
fn bridges_corpus_is_cs() {
    check("bridges", CGame::bridges());
}

#[test]
fn cube_corpus_is_cs() {
    check("cube", CGame::cube());
}

#[test]
fn dominosa_corpus_is_cs() {
    check("dominosa", CGame::dominosa());
}

#[test]
fn fifteen_corpus_is_cs() {
    check("fifteen", CGame::fifteen());
}

#[test]
fn filling_corpus_is_cs() {
    check("filling", CGame::filling());
}

#[test]
fn flip_corpus_is_cs() {
    check("flip", CGame::flip());
}

#[test]
fn flood_corpus_is_cs() {
    check("flood", CGame::flood());
}

#[test]
fn galaxies_corpus_is_cs() {
    check("galaxies", CGame::galaxies());
}

#[test]
fn guess_corpus_is_cs() {
    check("guess", CGame::guess());
}

#[test]
fn inertia_corpus_is_cs() {
    check("inertia", CGame::inertia());
}

#[test]
fn keen_corpus_is_cs() {
    check("keen", CGame::keen());
}

#[test]
fn lightup_corpus_is_cs() {
    check("lightup", CGame::lightup());
}

#[test]
fn loopy_corpus_is_cs() {
    check("loopy", CGame::loopy());
}

#[test]
fn magnets_corpus_is_cs() {
    check("magnets", CGame::magnets());
}

#[test]
fn map_corpus_is_cs() {
    check("map", CGame::map());
}

#[test]
fn mosaic_corpus_is_cs() {
    check("mosaic", CGame::mosaic());
}

#[test]
fn net_corpus_is_cs() {
    check("net", CGame::net());
}

#[test]
fn netslide_corpus_is_cs() {
    check("netslide", CGame::netslide());
}

#[test]
fn palisade_corpus_is_cs() {
    check("palisade", CGame::palisade());
}

#[test]
fn pattern_corpus_is_cs() {
    check("pattern", CGame::pattern());
}

#[test]
fn pearl_corpus_is_cs() {
    check("pearl", CGame::pearl());
}

#[test]
fn pegs_corpus_is_cs() {
    check("pegs", CGame::pegs());
}

#[test]
fn range_corpus_is_cs() {
    check("range", CGame::range());
}

#[test]
fn rect_corpus_is_cs() {
    check("rect", CGame::rect());
}

#[test]
fn samegame_corpus_is_cs() {
    check("samegame", CGame::samegame());
}

#[test]
fn signpost_corpus_is_cs() {
    check("signpost", CGame::signpost());
}

#[test]
fn singles_corpus_is_cs() {
    check("singles", CGame::singles());
}

#[test]
fn sixteen_corpus_is_cs() {
    check("sixteen", CGame::sixteen());
}

#[test]
fn slant_corpus_is_cs() {
    check("slant", CGame::slant());
}

#[test]
fn solo_corpus_is_cs() {
    check("solo", CGame::solo());
}

#[test]
fn tents_corpus_is_cs() {
    check("tents", CGame::tents());
}

#[test]
fn towers_corpus_is_cs() {
    check("towers", CGame::towers());
}

#[test]
fn tracks_corpus_is_cs() {
    check("tracks", CGame::tracks());
}

#[test]
fn twiddle_corpus_is_cs() {
    check("twiddle", CGame::twiddle());
}

#[test]
fn undead_corpus_is_cs() {
    check("undead", CGame::undead());
}

#[test]
fn untangle_corpus_is_cs() {
    check("untangle", CGame::untangle());
}

#[test]
fn unequal_corpus_is_cs() {
    check("unequal", CGame::unequal());
}

#[test]
fn unruly_corpus_is_cs() {
    check("unruly", CGame::unruly());
}
