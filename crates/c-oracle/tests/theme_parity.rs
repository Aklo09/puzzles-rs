//! The Classic theme against C's colours.
//!
//! * Classic is generated here from the C code (D7c): role values from
//!   C's conventions with the default background (0.9 grey) and
//!   `game_mkhighlight` of it, each ported game's `Specific` colours from
//!   its C `colours()`, and an override for every entry where Classic
//!   would otherwise differ. The checked-in
//!   `puzzles-theme/themes/classic.toml` must equal the generated text;
//!   regenerate it with `PUZZLES_UPDATE_CLASSIC=1 cargo test -p c-oracle
//!   --features oracle theme_parity`.
//! * Palette parity (D7d): every ported game's palette resolved with the
//!   built-in Classic equals its C `colours()` within float epsilon.
//! * The bevel arithmetic equals C's `game_mkhighlight_specific` exactly.

use std::collections::BTreeMap;

use c_oracle::{CGame, c_mkhighlight};
use proptest::prelude::*;
use puzzles_core::game::Game;
use puzzles_core::palette::{ColourSpec, PaletteEntry};
use puzzles_theme::{Rgb, Theme, ThemeSet, bevel, game_key, series_key};

/// Largest component difference between Classic and C: C's `bg / 3`
/// against the port's `bg * (1/3)` differ in the last bit.
const EPSILON: f32 = 1e-6;

/// A ported game: its name, palette, C original, and C's palette index
/// for each of its entries, empty when they are the same. A port can
/// give a C alias an entry of its own (Mosaic's clue text colours, C's
/// `COL_TEXT_DARK = COL_MARKED`), which must equal the aliased colour.
struct Ported {
    name: &'static str,
    palette: &'static [PaletteEntry],
    c_game: CGame,
    c_colours: &'static [usize],
}

impl Ported {
    /// C's colour for each of the port's entries.
    fn c_colours(&self) -> Vec<Rgb> {
        let c: Vec<Rgb> = self.c_game.colours().into_iter().map(rgb).collect();
        if self.c_colours.is_empty() {
            return c;
        }
        assert_eq!(self.c_colours.len(), self.palette.len(), "{}", self.name);
        self.c_colours.iter().map(|&i| c[i]).collect()
    }
}

/// The ported games, with their C originals. Add each game as it is
/// ported, then regenerate Classic.
fn ported() -> Vec<Ported> {
    let game = |name, palette, c_game| Ported {
        name,
        palette,
        c_game,
        c_colours: &[],
    };
    vec![
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 11, 11, 9],
            // Black Box's cursor on arena squares and on balls, and its
            // cross (also in blackbox_parity.rs).
            ..game(
                puzzles_games::blackbox::BlackBox::NAME,
                puzzles_games::blackbox::BlackBox::PALETTE,
                CGame::blackbox(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 1, 1, 1, 1],
            // Bridges' crosses and numbers (also in bridges_parity.rs).
            ..game(
                puzzles_games::bridges::Bridges::NAME,
                puzzles_games::bridges::Bridges::PALETTE,
                CGame::bridges(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 0, 2, 1],
            // Cube's solid (also in cube_parity.rs).
            ..game(
                puzzles_games::cube::Cube::NAME,
                puzzles_games::cube::Cube::PALETTE,
                CGame::cube(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 6, 7, 1, 4],
            // Dominosa's highlights on dominoes and its cursor (also in
            // dominosa_parity.rs).
            ..game(
                puzzles_games::dominosa::Dominosa::NAME,
                puzzles_games::dominosa::Dominosa::PALETTE,
                CGame::dominosa(),
            )
        },
        game(
            puzzles_games::fifteen::Fifteen::NAME,
            puzzles_games::fifteen::Fifteen::PALETTE,
            CGame::fifteen(),
        ),
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 1, 1],
            // Filling's clues and borders (also in filling_parity.rs).
            ..game(
                puzzles_games::filling::Filling::NAME,
                puzzles_games::filling::Filling::PALETTE,
                CGame::filling(),
            )
        },
        game(
            puzzles_games::flip::Flip::NAME,
            puzzles_games::flip::Flip::PALETTE,
            CGame::flip(),
        ),
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 1, 1],
            // Flood's cursor and next-move dot (also in flood_parity.rs).
            ..game(
                puzzles_games::flood::Flood::NAME,
                puzzles_games::flood::Flood::PALETTE,
                CGame::flood(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 4, 4, 8, 8, 8],
            // Galaxies' dot outlines, the grid in black regions and the cursor
            // on these and on dots (also in galaxies_parity.rs).
            ..game(
                puzzles_games::galaxies::Galaxies::NAME,
                puzzles_games::galaxies::Galaxies::PALETTE,
                CGame::galaxies(),
            )
        },
        game(
            puzzles_games::guess::Guess::NAME,
            puzzles_games::guess::Guess::PALETTE,
            CGame::guess(),
        ),
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 3, 1, 2, 2, 5],
            // Inertia's grid lines, stop squares, glints and flashes (also
            // in inertia_parity.rs).
            ..game(
                puzzles_games::inertia::Inertia::NAME,
                puzzles_games::inertia::Inertia::PALETTE,
                CGame::inertia(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 1, 1],
            // Keen's clues and the lines around blocks have their own colours (also in keen_parity.rs).
            ..game(
                puzzles_games::keen::Keen::NAME,
                puzzles_games::keen::Keen::PALETTE,
                CGame::keen(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 6, 6, 3, 5, 2, 2, 2, 1],
            // Light Up's cursor on lit and black squares, numbers, outline of
            // lights, marks and flash (also in lightup_parity.rs).
            ..game(
                puzzles_games::lightup::LightUp::NAME,
                puzzles_games::lightup::LightUp::PALETTE,
                CGame::lightup(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 1, 1],
            // Loopy's clues and dots (also in loopy_parity.rs).
            ..game(
                puzzles_games::loopy::Loopy::NAME,
                puzzles_games::loopy::Loopy::PALETTE,
                CGame::loopy(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 4, 3, 4, 10],
            // Magnets' symbols, also at the cursor (also in magnets_parity.rs).
            ..game(
                puzzles_games::magnets::Magnets::NAME,
                puzzles_games::magnets::Magnets::PALETTE,
                CGame::magnets(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 1, 1, 1, 1, 1],
            // Map's numbers, cursor and coloured borders (also in map_parity.rs).
            ..game(
                puzzles_games::map::Map::NAME,
                puzzles_games::map::Map::PALETTE,
                CGame::map(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 3, 3, 4, 5],
            // Mosaic's clue text colours (also in mosaic_parity.rs).
            ..game(
                puzzles_games::mosaic::Mosaic::NAME,
                puzzles_games::mosaic::Mosaic::PALETTE,
                CGame::mosaic(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 3, 3, 3, 3, 3, 1, 0],
            // Net's outlines, source and cursor (also in net_parity.rs).
            ..game(
                puzzles_games::net::Net::NAME,
                puzzles_games::net::Net::PALETTE,
                CGame::net(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 5, 3, 3, 3, 3],
            // Netslide's cursor, outlines and centre (also in
            // netslide_parity.rs).
            ..game(
                puzzles_games::netslide::Netslide::NAME,
                puzzles_games::netslide::Netslide::PALETTE,
                CGame::netslide(),
            )
        },
        game(
            puzzles_games::nullgame::NullGame::NAME,
            puzzles_games::nullgame::NullGame::PALETTE,
            CGame::nullgame(),
        ),
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 2, 2],
            // Palisade's clues and cursor (also in palisade_parity.rs).
            ..game(
                puzzles_games::palisade::Palisade::NAME,
                puzzles_games::palisade::Palisade::PALETTE,
                CGame::palisade(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 6, 6],
            // Pattern's cursor on white and on black squares (also in pattern_parity.rs).
            ..game(
                puzzles_games::pattern::Pattern::NAME,
                puzzles_games::pattern::Pattern::PALETTE,
                CGame::pattern(),
            )
        },
        Ported {
            c_colours: &[0, 2, 3, 4, 5, 6, 7, 8, 9, 3, 3, 3, 3],
            // Pearl's black circles, outlines and crosses (also in pearl_parity.rs).
            ..game(
                puzzles_games::pearl::Pearl::NAME,
                puzzles_games::pearl::Pearl::PALETTE,
                CGame::pearl(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 2, 1],
            // Pegs's holes, with and without the cursor (also in
            // pegs_parity.rs).
            ..game(
                puzzles_games::pegs::Pegs::NAME,
                puzzles_games::pegs::Pegs::PALETTE,
                CGame::pegs(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 1, 1, 1, 3, 1, 2],
            // Range's black squares, numbers, dots, flash and cursor (also
            // in range_parity.rs).
            ..game(
                puzzles_games::range::Range::NAME,
                puzzles_games::range::Range::PALETTE,
                CGame::range(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 7],
            // The cursor on finished rectangles (also in rect_parity.rs).
            ..game(
                puzzles_games::rect::Rectangles::NAME,
                puzzles_games::rect::Rectangles::PALETTE,
                CGame::rect(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 12, 12, 13],
            // Same Game's cursor on each kind of square (also in
            // samegame_parity.rs).
            ..game(
                puzzles_games::samegame::SameGame::NAME,
                puzzles_games::samegame::SameGame::PALETTE,
                CGame::samegame(),
            )
        },
        game(
            puzzles_games::signpost::Signpost::NAME,
            puzzles_games::signpost::Signpost::PALETTE,
            CGame::signpost(),
        ),
        Ported {
            c_colours: &[0, 2, 3, 3, 3, 5, 6, 7, 7, 8],
            // Singles' numbers, circles, and cursor on black squares (also in
            // singles_parity.rs). C has two more colours that it doesn't use.
            ..game(
                puzzles_games::singles::Singles::NAME,
                puzzles_games::singles::Singles::PALETTE,
                CGame::singles(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 3, 1, 2, 3, 1],
            // Sixteen's arrow and cursor colours (also in
            // sixteen_parity.rs).
            ..game(
                puzzles_games::sixteen::Sixteen::NAME,
                puzzles_games::sixteen::Sixteen::PALETTE,
                CGame::sixteen(),
            )
        },
        game(
            puzzles_games::slant::Slant::NAME,
            puzzles_games::slant::Slant::PALETTE,
            CGame::slant(),
        ),
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 2, 8],
            // Solo's lines around blocks and sums of cages (also in solo_parity.rs).
            ..game(
                puzzles_games::solo::Solo::NAME,
                puzzles_games::solo::Solo::PALETTE,
                CGame::solo(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 1, 6, 1, 1, 1],
            // Tents' numbers, cursor and outline of warnings (also in
            // tents_parity.rs).
            ..game(
                puzzles_games::tents::Tents::NAME,
                puzzles_games::tents::Tents::PALETTE,
                CGame::tents(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 1, 0, 0],
            // Towers' numbers and given heights, and the sides of towers, have their own colours (also in towers_parity.rs).
            ..game(
                puzzles_games::towers::Towers::NAME,
                puzzles_games::towers::Towers::PALETTE,
                CGame::towers(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 5, 8, 9],
            // Tracks' crosses (also in tracks_parity.rs).
            ..game(
                puzzles_games::tracks::Tracks::NAME,
                puzzles_games::tracks::Tracks::PALETTE,
                CGame::tracks(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 5],
            // Twiddle's orientation triangle (also in twiddle_parity.rs).
            ..game(
                puzzles_games::twiddle::Twiddle::NAME,
                puzzles_games::twiddle::Twiddle::PALETTE,
                CGame::twiddle(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 2, 0, 2],
            // Undead's outlines, eyes and hair (also in undead_parity.rs).
            ..game(
                puzzles_games::undead::Undead::NAME,
                puzzles_games::undead::Undead::PALETTE,
                CGame::undead(),
            )
        },
        Ported {
            c_colours: &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 5, 6, 7, 8],
            // Untangle's numbers have their own colours (also in untangle_parity.rs).
            ..game(
                puzzles_games::untangle::Untangle::NAME,
                puzzles_games::untangle::Untangle::PALETTE,
                CGame::untangle(),
            )
        },
        Ported {
            c_colours: &[0, 1, 2, 3, 4, 5, 6, 7, 1],
            // Unequal's bars have their own colour (also in unequal_parity.rs).
            ..game(
                puzzles_games::unequal::Unequal::NAME,
                puzzles_games::unequal::Unequal::PALETTE,
                CGame::unequal(),
            )
        },
        game(
            puzzles_games::unruly::Unruly::NAME,
            puzzles_games::unruly::Unruly::PALETTE,
            CGame::unruly(),
        ),
    ]
}

fn rgb(c: [f32; 3]) -> Rgb {
    Rgb::new(c[0], c[1], c[2])
}

/// Classic's role values: the colours most C games use for each role
/// (a survey of the 40 `colours()` functions), computed as C computes
/// them from the default background. Roles the games disagree on have
/// provisional values; ported games that differ get overrides.
fn classic_roles() -> BTreeMap<String, Rgb> {
    // The null game's only colour is the front end's default.
    let bg = rgb(CGame::nullgame().colours()[0]);
    let [_, highlight, lowlight] = c_mkhighlight(bg.to_array());
    let roles = [
        ("background", bg),
        ("highlight", rgb(highlight)),
        ("lowlight", rgb(lowlight)),
        ("ink", Rgb::BLACK),
        ("grid", Rgb::BLACK),
        ("cursor", Rgb::new(1.0, 0.0, 0.0)),
        ("error", Rgb::new(1.0, 0.0, 0.0)),
        ("flash", Rgb::WHITE),
        ("clue", Rgb::BLACK),
        ("user_entry", Rgb::new(0.0, 0.6 * bg.g, 0.0)),
        ("pencil", Rgb::new(0.5 * bg.r, 0.5 * bg.g, bg.b)),
        // Provisional: no common C value.
        ("done", Rgb::new(0.0, 0.5, 0.0)),
        ("hint", Rgb::new(1.0, 0.0, 0.0)),
        ("selected", Rgb::new(0.5 * bg.r, 0.5 * bg.g, bg.b)),
        ("faint", Rgb::grey(0.5 * bg.r)),
        ("filled", Rgb::BLACK),
    ];
    roles.into_iter().map(|(k, v)| (k.to_owned(), v)).collect()
}

fn resolve(theme: &Theme, name: &str, palette: &[PaletteEntry]) -> Vec<Rgb> {
    let mut set = ThemeSet::default();
    set.insert(theme.clone());
    set.resolve(&theme.name, name, palette)
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn generate() -> Theme {
    let mut theme = Theme {
        name: "Classic".into(),
        roles: classic_roles(),
        ..Theme::default()
    };
    for game in ported() {
        let (name, palette) = (game.name, game.palette);
        let c = game.c_colours();
        assert_eq!(c.len(), palette.len(), "{name}: palette size");
        let key = game_key(name);
        let mut colours = puzzles_theme::GameColours::default();
        for (entry, &colour) in palette.iter().zip(&c) {
            match entry.spec {
                ColourSpec::Specific(k) => {
                    colours.specific.insert(k.to_owned(), colour);
                }
                // The first game using a series colour supplies it; later
                // games that differ get overrides.
                ColourSpec::Series(series, n) => {
                    let list = theme
                        .series
                        .entry(series_key(series).to_owned())
                        .or_default();
                    match usize::from(n).cmp(&list.len()) {
                        std::cmp::Ordering::Equal => list.push(colour),
                        std::cmp::Ordering::Less => {}
                        std::cmp::Ordering::Greater => {
                            panic!("{name}: series {series:?} skips colours")
                        }
                    }
                }
                _ => {}
            }
        }
        theme.games.insert(key.clone(), colours);
        // Override entries until every one matches; overriding a base
        // also fixes the entries derived from it.
        loop {
            let resolved = resolve(&theme, name, palette);
            let Some(i) = (0..palette.len()).find(|&i| resolved[i].max_difference(c[i]) > EPSILON)
            else {
                break;
            };
            theme
                .games
                .get_mut(&key)
                .expect("inserted above")
                .overrides
                .insert(palette[i].key(), c[i]);
        }
    }
    theme
}

#[test]
fn classic_theme_is_generated_from_c() {
    let text = format!(
        "# The Classic theme: the C colours, with the default background 0.9 grey.\n\
         # Generated by c-oracle/tests/theme_parity.rs; do not edit.\n\
         # Regenerate: PUZZLES_UPDATE_CLASSIC=1 cargo test -p c-oracle --features oracle theme_parity\n\
         {}",
        generate().to_toml()
    );
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../puzzles-theme/themes/classic.toml");
    if std::env::var_os("PUZZLES_UPDATE_CLASSIC").is_some() {
        std::fs::write(&path, &text).expect("write classic.toml");
    }
    let file = std::fs::read_to_string(&path).expect("classic.toml");
    assert_eq!(
        file.replace("\r\n", "\n"),
        text,
        "classic.toml is out of date; regenerate it (see this file's header)"
    );
}

#[test]
fn palettes_match_c_under_classic() {
    let set = ThemeSet::builtin();
    for game in ported() {
        let (name, palette) = (game.name, game.palette);
        let resolved = set.resolve("Classic", name, palette).expect("resolves");
        let c = game.c_colours();
        assert_eq!(resolved.len(), c.len(), "{name}: palette size");
        for (i, (r, &c)) in resolved.iter().zip(&c).enumerate() {
            assert!(
                r.max_difference(c) <= EPSILON,
                "{name} entry {i} ({}): {r} vs C {:?}",
                palette[i].name,
                c
            );
        }
    }
}

proptest! {
    #[test]
    fn bevel_matches_c(r in 0.0_f32..=1.0, g in 0.0_f32..=1.0, b in 0.0_f32..=1.0) {
        let ours = bevel(Rgb::new(r, g, b));
        let [base, hi, lo] = c_mkhighlight([r, g, b]);
        prop_assert_eq!(ours.base.to_array().map(f32::to_bits), base.map(f32::to_bits));
        prop_assert_eq!(ours.highlight.to_array().map(f32::to_bits), hi.map(f32::to_bits));
        prop_assert_eq!(ours.lowlight.to_array().map(f32::to_bits), lo.map(f32::to_bits));
    }
}

#[test]
fn bevel_matches_c_at_the_edges() {
    for c in [
        [0.0, 0.0, 0.0],
        [1.0, 1.0, 1.0],
        [0.9, 0.9, 0.9],
        [0.1, 0.1, 0.1],
        [1.0, 0.0, 0.0],
        [0.5, 0.5, 0.5],
    ] {
        let ours = bevel(rgb(c));
        let [base, hi, lo] = c_mkhighlight(c);
        assert_eq!(
            [ours.base, ours.highlight, ours.lowlight].map(Rgb::to_array),
            [base, hi, lo],
            "{c:?}"
        );
    }
}
