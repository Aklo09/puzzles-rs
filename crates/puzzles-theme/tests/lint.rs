//! The theme lint (D7 §7d and the themes decision): every built-in theme
//! has every role and every series Classic has (Classic grows series as
//! games need them), and the app's own themes keep foreground roles
//! readable against the background (WCAG contrast). Classic is C's
//! palette and is exempt from the contrast check.

use puzzles_core::palette::{ColourRef, ColourSpec, DeriveOp, PaletteEntry, Role, Series};
use puzzles_theme::{ROLES, Rgb, SERIES, ThemeSet, role_key, series_key};

/// WCAG relative luminance of an sRGB colour.
fn luminance(c: Rgb) -> f32 {
    let lin = |v: f32| {
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(c.r) + 0.7152 * lin(c.g) + 0.0722 * lin(c.b)
}

/// WCAG contrast ratio, from 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (la, lb) = (luminance(a), luminance(b));
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

fn role(themes: &ThemeSet, theme: &str, role: Role) -> Rgb {
    let palette = [PaletteEntry {
        name: "x",
        spec: ColourSpec::Role(role),
    }];
    themes.resolve(theme, "lint", &palette).expect("defined")[0]
}

#[test]
fn every_theme_has_every_role_and_classics_series() {
    let themes = ThemeSet::builtin();
    let classic = themes.get("classic").expect("built in");
    for name in themes.names() {
        for r in ROLES {
            let palette = [PaletteEntry {
                name: "x",
                spec: ColourSpec::Role(r),
            }];
            assert!(
                themes.resolve(&name, "lint", &palette).is_ok(),
                "{name}: no {}",
                role_key(r)
            );
        }
        let theme = themes.get(&name).expect("listed");
        for series in SERIES {
            let Some(needed) = classic.series.get(series_key(series)) else {
                continue;
            };
            let own = theme.series.get(series_key(series)).map_or(0, Vec::len);
            let has = if name.eq_ignore_ascii_case("classic") {
                needed.len()
            } else {
                own
            };
            assert!(
                has >= needed.len(),
                "{name}: series {} has {has} colours, Classic {}",
                series_key(series),
                needed.len()
            );
        }
    }
}

#[test]
fn dark_themes_set_every_role_themselves() {
    // So that only game-specific and derived colours are adapted.
    let themes = ThemeSet::builtin();
    for name in themes.names().into_iter().filter(|n| themes.is_dark(n)) {
        let theme = themes.get(&name).expect("listed");
        for r in ROLES {
            assert!(
                theme.roles.contains_key(role_key(r)),
                "{name}: {}",
                role_key(r)
            );
        }
    }
}

#[test]
fn foreground_roles_are_readable() {
    let themes = ThemeSet::builtin();
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let bg = role(&themes, &name, Role::Background);
        for (r, needed) in [
            (Role::Ink, 4.5),
            (Role::Clue, 4.5),
            (Role::UserEntry, 4.5),
            (Role::Error, 3.0),
            (Role::Grid, 3.0),
        ] {
            let ratio = contrast(role(&themes, &name, r), bg);
            assert!(
                ratio >= needed,
                "{name}: {} contrast {ratio:.2} < {needed}",
                role_key(r)
            );
        }
        let ui = themes.ui_colours(&name).expect("complete");
        assert!(contrast(ui.text, ui.panel) >= 4.5, "{name}: UI text");
    }
}

#[test]
fn dark_adapts_what_it_takes_from_light() {
    // Own test themes: the built-in Dark tunes Flip by hand.
    let mut themes = ThemeSet::builtin();
    let light = "name = \"T-light\"\nextends = \"Light\"\n[game.test]\nright = \"#ffffff\"\n";
    let dark = "name = \"T-dark\"\nextends = \"T-light\"\ndark = true\n[roles]\nbackground = \"#1c1c1f\"\n";
    themes.insert(puzzles_theme::Theme::from_toml(light).unwrap());
    themes.insert(puzzles_theme::Theme::from_toml(dark).unwrap());
    let palette = [
        PaletteEntry {
            name: "Background",
            spec: ColourSpec::Role(Role::Background),
        },
        PaletteEntry {
            name: "Right",
            spec: ColourSpec::Specific("right"),
        },
        PaletteEntry {
            name: "Wrong",
            spec: ColourSpec::Derived {
                base: puzzles_core::palette::ColourRef(0),
                op: puzzles_core::palette::DeriveOp::Shade(1.0 / 3.0),
            },
        },
        PaletteEntry {
            name: "Peg",
            spec: ColourSpec::Series(puzzles_core::palette::Series::Pieces, 0),
        },
    ];
    let light = themes.resolve("t-light", "test", &palette).unwrap();
    let dark = themes.resolve("t-dark", "test", &palette).unwrap();
    let l = puzzles_theme::lightness;
    // A white Specific colour, lighter than the light background, ends up
    // darker than the dark one; a dark derived colour ends up light.
    assert!(l(light[1]) > l(light[0]) && l(dark[1]) < l(dark[0]));
    assert!(l(light[2]) < l(light[0]) && l(dark[2]) > l(dark[0]) + 0.3);
    // Series are never mirrored: T-dark has none, so Light's come as they
    // are.
    assert_eq!(dark[3], light[3]);
}

/// Guess marks right colour in the right place black and right colour in
/// the wrong place white (C, every Mastermind set): in every theme the
/// first stays the darker, which mirroring for a dark theme would swap.
#[test]
fn guess_feedback_keeps_its_meaning() {
    let themes = ThemeSet::builtin();
    let palette = [
        PaletteEntry {
            name: "correct_place",
            spec: ColourSpec::Specific("correct_place"),
        },
        PaletteEntry {
            name: "correct_colour",
            spec: ColourSpec::Specific("correct_colour"),
        },
    ];
    for name in themes.names() {
        let c = themes.resolve(&name, "guess", &palette).expect("defined");
        assert!(
            luminance(c[0]) < luminance(c[1]),
            "{name}: right place {:?} must be darker than right colour {:?}",
            c[0],
            c[1]
        );
    }
}

/// Signpost writes on 16 colours, and mixes the text's colour into them. In
/// Dark these mixes come from its own colours: mirroring Light's would give
/// faded text on squares it doesn't belong to.
#[test]
fn signpost_chains_are_readable() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let mix = |with, t| ColourSpec::Derived {
        base: ColourRef(4),
        op: DeriveOp::Mix {
            with: ColourRef(with),
            t,
        },
    };
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        for chain in 0..16 {
            let palette = [
                entry("Ink", ColourSpec::Role(Role::Ink)),
                entry("Cursor", ColourSpec::Role(Role::Cursor)),
                entry("Error", ColourSpec::Role(Role::Error)),
                entry("Given", ColourSpec::Specific("given")),
                entry("Chain", ColourSpec::Series(Series::Chains, chain)),
                entry("Faded", mix(0, 0.5)),
            ];
            let c = themes
                .resolve(&name, "signpost", &palette)
                .expect("defined");
            let ratio = |i: usize| contrast(c[i], c[4]);
            assert!(
                ratio(0) >= 4.5,
                "{name}: ink on chain {chain}: {:.2}",
                ratio(0)
            );
            assert!(
                ratio(1) >= 3.0,
                "{name}: cursor on chain {chain}: {:.2}",
                ratio(1)
            );
            // Only chain 0, for real numbers, has these.
            if chain == 0 {
                assert!(ratio(2) >= 3.0, "{name}: error {:.2}", ratio(2));
                assert!(ratio(3) >= 4.5, "{name}: given {:.2}", ratio(3));
            }
            let halfway = f32::midpoint(c[0].g, c[4].g);
            assert!(
                (c[5].g - halfway).abs() < 1e-5,
                "{name}: mix on chain {chain}"
            );
        }
    }
}

/// Magnets draws signs on dominoes of every colour and at the cursor.
#[test]
fn magnets_signs_are_readable() {
    let themes = ThemeSet::builtin();
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let own = |key| {
            let spec = ColourSpec::Specific(key);
            let palette = [PaletteEntry { name: key, spec }];
            themes.resolve(&name, "magnets", &palette).expect("defined")[0]
        };
        let background = role(&themes, &name, Role::Background);
        for key in ["positive", "negative", "neutral"] {
            for (colour, on, needed) in [
                (own(key), background, 3.0),
                (own("symbol"), own(key), 4.5),
                (own("error_symbol"), own(key), 3.0),
            ] {
                let ratio = contrast(colour, on);
                assert!(ratio >= needed, "{name}: {key}: {ratio:.2} < {needed}");
            }
        }
        for (key, on, needed) in [
            ("done_clue", background, 4.5),
            ("mark", own("empty"), 4.5),
            ("cursor_symbol", own("cursor"), 4.5),
            ("cursor_error_symbol", own("cursor"), 4.5),
            ("cursor_mark", own("cursor"), 4.5),
        ] {
            let ratio = contrast(own(key), on);
            assert!(ratio >= needed, "{name}: {key}: {ratio:.2} < {needed}");
        }
    }
}

/// Pattern has squares of three kinds, which have to look different, with lines
/// and the cursor on them.
#[test]
fn pattern_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("empty"),
        own("unknown"),
        own("full"),
        own("grid"),
        own("cursor_guide"),
        own("cursor"),
        own("empty_cursor"),
        own("full_cursor"),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "pattern", &palette).expect("defined");
        for (entry, on, least) in [
            (3, &[1][..], 7.0),
            (2, &[1, 3], 2.0),
            (4, &[1, 2, 3], 2.4),
            (5, &[0], 4.5),
            (6, &[2], 3.0),
            (7, &[1], 3.0),
            (8, &[3], 3.0),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Galaxies draws lines, arrows, dots and the cursor on unfinished squares and in
/// regions of two colours.
#[test]
fn galaxies_shows_on_every_region() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("white_region"),
        own("black_region"),
        entry("line", ColourSpec::Role(Role::Ink)),
        own("arrow"),
        own("grid"),
        own("black_region_grid"),
        entry("cursor", ColourSpec::Role(Role::Cursor)),
        own("black_region_cursor"),
        own("white_dot"),
        own("black_dot"),
        own("dot_outline"),
        own("white_dot_cursor"),
        own("black_dot_cursor"),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes
            .resolve(&name, "galaxies", &palette)
            .expect("defined");
        for (entry, on, least) in [
            // Lines, and arrows that are being dragged, are on all three.
            (3, &[0, 1, 2][..], 4.0),
            (4, &[0, 1, 2], 4.0),
            (5, &[0, 1], 3.0),
            (6, &[2], 3.0),
            (7, &[0, 1], 3.0),
            (8, &[2], 3.0),
            // White dots against black ones, also under the cursor.
            (9, &[10], 4.5),
            (12, &[13], 3.0),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
        // A dot shows by itself or by its outline.
        for dot in [9, 10] {
            for on in [0, 1, 2] {
                let ratio = contrast(c[dot], c[on]).max(contrast(c[11], c[on]));
                let (dot, on) = (palette[dot].name, palette[on].name);
                println!("{name}: {dot} on {on}: {ratio:.2}");
                assert!(ratio >= 4.0, "{name}: {dot} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Rectangles draws its numbers and lines on four kinds of squares.
#[test]
fn rectangles_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("correct"),
        own("cursor"),
        own("correct_cursor"),
        entry("clue", ColourSpec::Role(Role::Clue)),
        entry("line", ColourSpec::Role(Role::Ink)),
        own("grid"),
        own("drag"),
        own("erase"),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes
            .resolve(&name, "rectangles", &palette)
            .expect("defined");
        // The cursor's square has lines around it that show on its neighbours.
        for (entry, on, least) in [
            (4, &[0, 1, 2, 3][..], 4.5),
            (5, &[0, 1, 2, 3], 4.5),
            (6, &[0, 1], 3.0),
            (7, &[0, 1], 3.0),
            (8, &[0, 1], 3.0),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Tracks draws rails, crosses and the cursor on squares of several colours.
#[test]
fn tracks_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("track_background"),
        own("drag_on"),
        own("drag_off"),
        own("error_background"),
        entry("cursor", ColourSpec::Role(Role::Cursor)),
        entry("error", ColourSpec::Role(Role::Error)),
        own("track"),
        own("track_clue"),
        own("sleeper"),
        own("flash"),
        own("mark"),
        own("drag_on_mark"),
        own("drag_off_mark"),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes
            .resolve(&name, "traintracks", &palette)
            .expect("defined");
        for (entry, on, least) in [
            (1, &[0][..], 1.2),
            (2, &[0, 1], 1.4),
            (5, &[0, 1], 3.0),
            (6, &[0, 1, 4], 3.0),
            (7, &[1], 3.0),
            (8, &[1], 7.0),
            (8, &[7], 1.9),
            (9, &[1], 2.4),
            (10, &[7], 1.7),
            (11, &[0, 1, 2, 3], 2.4),
            (12, &[0, 1], 4.5),
            (13, &[0], 1.6),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Tents draws lines, trees, tents and marks on grass, and some of these on the
/// background or on warnings.
#[test]
fn tents_shows_on_grass() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let palette = [
            entry("background", ColourSpec::Role(Role::Background)),
            own("grass"),
            own("error"),
        ];
        let behind = themes.resolve(&name, "tents", &palette).expect("defined");
        for (key, on) in [
            ("grid", &[0, 1][..]),
            ("trunk", &[1]),
            ("leaf", &[1]),
            ("tent", &[1]),
            ("error", &[1]),
            ("error_trunk", &[1]),
            ("grass_cursor", &[1]),
            ("cursor", &[0]),
            ("error_mark", &[2]),
            ("error_outline", &[2]),
        ] {
            let colour = themes
                .resolve(&name, "tents", &[own(key)])
                .expect("defined")[0];
            for &i in on {
                let ratio = contrast(colour, behind[i]);
                let on = palette[i].name;
                assert!(ratio >= 3.0, "{name}: {key} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Light Up draws lights, marks and the cursor on dark, lit and black squares.
#[test]
fn lightup_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("lit"),
        entry("black", ColourSpec::Role(Role::Filled)),
        own("flash"),
        own("light"),
        own("light_outline"),
        own("error"),
        own("clue"),
        own("error_clue"),
        entry("mark", ColourSpec::Role(Role::Ink)),
        own("lit_mark"),
        entry("cursor", ColourSpec::Role(Role::Cursor)),
        own("lit_cursor"),
        own("black_cursor"),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "lightup", &palette).expect("defined");
        for (entry, on, least) in [
            (2, &[0, 1][..], 4.5),
            (7, &[2], 4.5),
            (8, &[2], 4.0),
            (9, &[0], 4.5),
            (10, &[1, 3], 4.5),
            (11, &[0], 3.0),
            (12, &[1, 3], 3.0),
            (13, &[2], 3.0),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
        // A light shows by itself or by its outline, and a clash as another
        // colour.
        for on in [1, 3] {
            for light in [4, 6] {
                let ratio = contrast(c[light], c[on]).max(contrast(c[5], c[on]));
                assert!(
                    ratio >= 3.0,
                    "{name}: light on {}: {ratio:.2}",
                    palette[on].name
                );
            }
        }
        assert!(
            contrast(c[4], c[6]) >= 2.4,
            "{name}: clash {:.2}",
            contrast(c[4], c[6])
        );
    }
}

/// Undead's monsters, numbers and letters are on plain and on selected squares,
/// and its monsters have outlines and hair.
#[test]
fn undead_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("highlight"),
        entry("text", ColourSpec::Role(Role::Clue)),
        own("done"),
        own("ghost"),
        own("zombie"),
        own("vampire"),
        own("outline"),
        own("eye"),
        own("hair"),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "undead", &palette).expect("defined");
        for (entry, on, least) in [
            (1, &[0][..], 1.3),
            (2, &[0, 1], 7.0),
            (3, &[0], 4.3),
            (3, &[2], 2.5),
            (7, &[4, 5, 6, 8], 7.0),
            (9, &[0, 6], 2.7),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Untangle's lines, points and numbers show on the background and in the flash,
/// and its points differ from each other.
#[test]
fn untangle_shows_on_every_background() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("flash1"),
        own("flash2"),
        own("edge"),
        entry("crossed_edge", ColourSpec::Role(Role::Error)),
        own("outline"),
        own("point"),
        own("dragged_point"),
        own("cursor_point"),
        own("neighbour_point"),
        own("number"),
        own("dragged_number"),
        own("cursor_number"),
        own("neighbour_number"),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes
            .resolve(&name, "untangle", &palette)
            .expect("defined");
        for (entry, on, least) in [
            (3, &[0, 1, 2][..], 3.8),
            (4, &[0], 4.3),
            (5, &[6, 7, 8, 9], 3.4),
            (6, &[0, 1, 2], 3.4),
            (7, &[6, 8, 9], 1.3),
            (8, &[6, 9], 1.7),
            (9, &[6], 1.1),
            (10, &[0, 1, 2], 4.5),
            (11, &[0, 1, 2], 7.0),
            (12, &[0], 4.4),
            (13, &[0], 4.5),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Towers' digits are on plain and on selected towers, and the sides of towers
/// differ from their tops and from each other.
#[test]
fn towers_show_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("highlight"),
        own("left_side"),
        own("front_side"),
        entry("grid", ColourSpec::Role(Role::Grid)),
        entry("clue", ColourSpec::Role(Role::Clue)),
        entry("user", ColourSpec::Role(Role::UserEntry)),
        entry("error", ColourSpec::Role(Role::Error)),
        entry("pencil", ColourSpec::Role(Role::Pencil)),
        own("done"),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "towers", &palette).expect("defined");
        for (entry, on, least) in [
            (1, &[0][..], 1.3),
            (2, &[0], 1.14),
            (3, &[0], 1.35),
            (3, &[2], 1.18),
            (4, &[0, 1, 2, 3], 2.1),
            (5, &[0, 1], 7.0),
            (6, &[0, 1], 3.4),
            (7, &[0, 1], 3.2),
            (8, &[0, 1], 3.0),
            (9, &[0], 4.3),
            (9, &[5], 2.5),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Unequal's numbers are on plain and on selected squares, and signs and bars on the
/// background. Those marked as done differ from the others.
#[test]
fn unequal_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let own = |key| entry(key, ColourSpec::Specific(key));
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        own("highlight"),
        entry("grid", ColourSpec::Role(Role::Grid)),
        entry("clue", ColourSpec::Role(Role::Clue)),
        own("bar"),
        own("done"),
        entry("user", ColourSpec::Role(Role::UserEntry)),
        entry("error", ColourSpec::Role(Role::Error)),
        entry("pencil", ColourSpec::Role(Role::Pencil)),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "unequal", &palette).expect("defined");
        for (entry, on, least) in [
            (1, &[0][..], 1.3),
            (2, &[0], 3.0),
            (3, &[0, 1], 7.0),
            (4, &[0], 7.0),
            (4, &[2, 5], 2.5),
            (5, &[0], 4.3),
            (5, &[3], 2.5),
            (6, &[0, 1], 3.4),
            (7, &[0, 1], 3.2),
            (8, &[0, 1], 3.0),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Keen's numbers, pencil marks and clues are on plain and on selected squares. The
/// lines around blocks differ from those between squares.
#[test]
fn keen_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        entry("highlight", ColourSpec::Specific("highlight")),
        entry("grid", ColourSpec::Role(Role::Grid)),
        entry("clue", ColourSpec::Role(Role::Clue)),
        entry("user", ColourSpec::Role(Role::UserEntry)),
        entry("error", ColourSpec::Role(Role::Error)),
        entry("pencil", ColourSpec::Role(Role::Pencil)),
        entry("border", ColourSpec::Role(Role::Ink)),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "keen", &palette).expect("defined");
        for (entry, on, least) in [
            (1, &[0][..], 1.3),
            (2, &[0], 3.0),
            (3, &[0, 1], 7.0),
            (4, &[0, 1], 3.4),
            (5, &[0, 1], 3.2),
            (6, &[0, 1], 3.0),
            (7, &[0], 7.0),
            (7, &[2], 2.5),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Singles' numbers and cursor are on white, black and wrong black squares.
#[test]
fn singles_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        entry("flash", ColourSpec::Specific("flash")),
        entry("black", ColourSpec::Role(Role::Filled)),
        entry("error", ColourSpec::Role(Role::Error)),
        entry("number", ColourSpec::Role(Role::Clue)),
        entry("black_number", ColourSpec::Specific("black_number")),
        entry("grid", ColourSpec::Role(Role::Grid)),
        entry("cursor", ColourSpec::Role(Role::Cursor)),
        entry("cursor_black", ColourSpec::Specific("cursor_black")),
        entry("circle", ColourSpec::Role(Role::Ink)),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "singles", &palette).expect("defined");
        for (entry, on, least) in [
            (1, &[0][..], 1.3),
            (2, &[0], 7.0),
            (3, &[0], 4.0),
            (4, &[0, 1], 7.0),
            (5, &[2, 3], 3.0),
            (6, &[0], 3.0),
            (7, &[0], 4.0),
            (8, &[2, 3], 3.0),
            (9, &[0, 1], 7.0),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Solo's numbers, marks and cages are on plain, diagonal and selected squares.
#[test]
fn solo_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        entry("diagonals", ColourSpec::Specific("diagonals")),
        entry("highlight", ColourSpec::Specific("highlight")),
        entry("grid", ColourSpec::Role(Role::Grid)),
        entry("clue", ColourSpec::Role(Role::Clue)),
        entry("user", ColourSpec::Role(Role::UserEntry)),
        entry("error", ColourSpec::Role(Role::Error)),
        entry("pencil", ColourSpec::Role(Role::Pencil)),
        entry("cage", ColourSpec::Specific("cage")),
        entry("sum", ColourSpec::Specific("sum")),
        entry("border", ColourSpec::Role(Role::Ink)),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "solo", &palette).expect("defined");
        for (entry, on, least) in [
            (1, &[0][..], 1.15),
            // On diagonals, blue on grey, it is the hue that shows.
            (2, &[0], 1.3),
            (3, &[0], 3.0),
            (4, &[0, 1, 2], 7.0),
            (5, &[0, 1, 2], 3.0),
            (6, &[0, 1, 2], 3.0),
            (7, &[0, 1, 2], 3.0),
            (8, &[0, 1, 2], 3.0),
            (9, &[0, 1, 2], 4.5),
            (10, &[0, 1, 3], 3.0),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Pearl's lines in all colours are on plain squares and under the cursor, and circles are
/// on lines too.
#[test]
fn pearl_shows_on_every_square() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        entry("cursor_square", ColourSpec::Specific("cursor_square")),
        entry("line", ColourSpec::Role(Role::Ink)),
        entry("straight", ColourSpec::Specific("straight")),
        entry("error", ColourSpec::Role(Role::Error)),
        entry("grid", ColourSpec::Role(Role::Grid)),
        entry("flash", ColourSpec::Specific("flash")),
        entry("drag_on", ColourSpec::Specific("drag_on")),
        entry("drag_off", ColourSpec::Specific("drag_off")),
        entry("corner", ColourSpec::Specific("corner")),
        entry("corner_outline", ColourSpec::Specific("corner_outline")),
        entry("straight_outline", ColourSpec::Specific("straight_outline")),
        entry("cross", ColourSpec::Role(Role::Ink)),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "pearl", &palette).expect("defined");
        for (entry, on, least) in [
            (1, &[0][..], 1.25),
            (2, &[0, 1], 7.0),
            // Black and white circles, whatever the theme.
            (3, &[9, 11], 15.0),
            (4, &[0, 1], 3.0),
            (5, &[0], 3.0),
            (6, &[0], 3.0),
            (7, &[0, 1], 2.8),
            // What goes away can be paler.
            (8, &[0], 2.3),
            // Each circle or its outline shows.
            (10, &[0, 1], 7.0),
            (12, &[0, 1], 7.0),
        ] {
            for &i in on {
                let ratio = contrast(c[entry], c[i]);
                let (entry, on) = (palette[entry].name, palette[i].name);
                println!("{name}: {entry} on {on}: {ratio:.2}");
                assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
            }
        }
    }
}

/// Loopy's edges in all colours and its clues are on the background.
#[test]
fn loopy_shows_on_the_background() {
    let themes = ThemeSet::builtin();
    let entry = |name, spec| PaletteEntry { name, spec };
    let palette = [
        entry("background", ColourSpec::Role(Role::Background)),
        entry("line", ColourSpec::Role(Role::Ink)),
        entry("unknown_line", ColourSpec::Specific("unknown_line")),
        entry("flash", ColourSpec::Specific("flash")),
        entry("error", ColourSpec::Role(Role::Error)),
        entry("clue_done", ColourSpec::Role(Role::Done)),
        entry("no_line", ColourSpec::Specific("no_line")),
        entry("clue", ColourSpec::Role(Role::Clue)),
        entry("dot", ColourSpec::Role(Role::Ink)),
    ];
    for name in themes.names().into_iter().filter(|n| n != "Classic") {
        let c = themes.resolve(&name, "loopy", &palette).expect("defined");
        for (entry, on, least) in [
            (1, 0, 7.0),
            (2, 0, 1.8),
            (3, 0, 4.5),
            (4, 0, 4.0),
            (5, 0, 2.9),
            // Faint, but there.
            (6, 0, 1.5),
            (7, 0, 7.0),
            (8, 0, 7.0),
            // What isn't decided, what is, and what is marked to have no line.
            (1, 2, 3.0),
            (6, 2, 1.1),
        ] {
            let ratio = contrast(c[entry], c[on]);
            let (entry, on) = (palette[entry].name, palette[on].name);
            println!("{name}: {entry} on {on}: {ratio:.2}");
            assert!(ratio >= least, "{name}: {entry} on {on}: {ratio:.2}");
        }
    }
}
