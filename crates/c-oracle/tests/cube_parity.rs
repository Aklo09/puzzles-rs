//! Differential tests: the Rust `cube` module against C's `cube.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random grids for every
//!   solid, give C's description.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * Play: random scripts of cursor keys, keypad digits, clicks and raw
//!   moves, on generated and on arbitrary descriptions, with every frame of
//!   every roll, compared step by step by the shared driver
//!   (`common/mod.rs`). Squares are at most 48 pixels: above that the port
//!   draws wider lines than C. The picture's size and what clicks do are
//!   compared at larger sizes too.
//! * Winning, and rolling on after it.
//! * Both mid-ends, stopped in the middle of rolls and of undoing and
//!   redoing them: the same frame, status and save file.
//! * The Custom dialog through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{CColours, Pair, RustSession, Step};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::cube::{Cube, Params, Solid};

/// C's index for each palette entry: the port gives the solid, which C draws
/// in the grid's colours, entries of its own (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 0, 2, 1];

const SOLIDS: [Solid; 4] = [
    Solid::Tetrahedron,
    Solid::Cube,
    Solid::Octahedron,
    Solid::Icosahedron,
];

fn decode(s: &str) -> Params {
    let mut p = Cube::default_params();
    Cube::decode_params(&mut p, s);
    p
}

fn encode(p: &Params) -> String {
    Cube::encode_params(p, true)
}

fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> (String, Option<String>) {
    let new = Cube::new_desc(p, &mut RandomState::new(seed), interactive);
    (new.desc, new.aux)
}

fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<Cube>, TestCaseError> {
    Pair::with_c_colours(CGame::cube(), p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Cube::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(p)))
        .collect();
    assert_eq!(rust, CGame::cube().presets());
}

fn check_params(s: &str, full: bool) {
    let c = CGame::cube();
    let p = decode(s);
    assert_eq!(Cube::encode_params(&p, full), c.encode_params(s, full));
    let rust = Cube::validate_params(&p, full).map_err(|e| e.message().to_owned());
    assert_eq!(rust, c.validate_params(s, full), "{s}");
}

/// C walks the whole grid to validate it, so the large sizes here are ones
/// it rejects before that.
#[test]
fn size_limits_match() {
    for solid in ["t", "c", "o", "i"] {
        for size in [
            "46341x46341",
            "46340x46341",
            "2147483647",
            "1x2147483647",
            "2147483647x0",
            "0x46341",
            "46341x0",
            "46341x1",
            "40000x20000",
            "20000x40000",
            "46000x100",
            "100x46000",
            "0",
            "0x1",
            "1x0",
            "-1x4",
            "4x-1",
        ] {
            // Cubes fit in many of these; C would take seconds.
            let fits = solid == "c" && decode(&format!("c{size}")).d1 != 46341;
            if !fits || size.len() < 6 {
                check_params(&format!("{solid}{size}"), true);
            }
        }
        // Every small grid, around the least each solid needs.
        for d1 in 0..9 {
            for d2 in 0..9 {
                check_params(&format!("{solid}{d1}x{d2}"), true);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn params_decode_encode_validate_match(
        s in "[tcoi]?[ +-]?[0-9]{0,2}(x[ +-]?[0-9]{0,2})?[a-z,:#]{0,2}",
        full: bool,
    ) {
        check_params(&s, full);
    }
}

/// Valid parameters with sides up to `max`.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (prop::sample::select(SOLIDS.to_vec()), 0..=max, 0..=max)
        .prop_map(|(solid, d1, d2)| Params { solid, d1, d2 })
        .prop_filter("too small", |p| Cube::validate_params(p, true).is_ok())
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    let c = CGame::cube();
    for (_, p) in Cube::presets().presets() {
        for seed in 0..500 {
            let seed = format!("{seed}");
            assert_eq!(
                rust_desc(p, seed.as_bytes(), true),
                c.new_desc(&encode(p), seed.as_bytes(), true),
                "{p:?}#{seed}"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(25),
        seed in seed(),
        interactive: bool,
    ) {
        prop_assert_eq!(
            rust_desc(&p, &seed, interactive),
            CGame::cube().new_desc(&encode(&p), &seed, interactive)
        );
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(5),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec!['0', 'f', 'A', 'g', ',', ' ', '-']),
    ) {
        let (mut desc, _) = rust_desc(&p, &seed, false);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Cube::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::cube().validate_desc(&encode(&p), &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0x1000, 0x2000, 0x3000]);
    let arrows = (0x209..=0x20c, mods.clone()).prop_map(|(b, m)| b | m);
    let keypad = (0x30..=0x39, mods).prop_map(|(b, m)| b | m | 0x4000);
    prop_oneof![
        8 => arrows,
        8 => keypad,
        5 => Just(0x200),
        1 => 0x200..=0x20e,
        1 => prop::sample::select(vec![
            0x1200, 0x4200, 0x4209, 0x420c, i32::from(b'8'), i32::from(b'a'),
        ]),
    ]
}

fn steps(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let across = (p.d1 + p.d2 + 2) * tilesize;
    let input = (-tilesize..across, -tilesize..across, button())
        .prop_map(|(x, y, button)| Step::Input { x, y, button });
    let raw = "[LRUD]x?".prop_map(Step::Execute);
    let junk = "[LRUDlrud0 ]{0,3}".prop_map(Step::Execute);
    let step = prop_oneof![12 => input, 6 => raw, 1 => junk];
    prop::collection::vec(step, 0..40)
}

/// A generated description, or one with any squares blue, starting anywhere
/// or on a square that isn't there.
fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let squares = rust_desc(&p, b"", true).0.find(',').expect("a comma");
    let any = prop::collection::vec("[0-9a-fA-F]", squares);
    prop_oneof![
        2 => seed().prop_map(move |seed| rust_desc(&p, &seed, true).0),
        1 => (any, 0..squares * 4 + 3).prop_map(|(hex, at)| format!("{},{at}", hex.concat())),
    ]
}

fn game() -> impl Strategy<Value = (Params, String, i32, Vec<Step>)> {
    (any_params(5), 1..=48_i32)
        .prop_flat_map(|(p, tilesize)| (Just(p), any_desc(p), Just(tilesize), steps(p, tilesize)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn play_matches((p, desc, tilesize, steps) in game()) {
        pair(&p, &desc, tilesize)?.run(&steps)?;
    }

    /// Where the port draws wider lines than C, the picture is still as
    /// large and every click still does the same.
    #[test]
    fn large_squares_only_change_the_drawing(
        (p, desc, tilesize, clicks) in (any_params(5), 49..=400_i32).prop_flat_map(|(p, ts)| {
            let across = (p.d1 + p.d2 + 2) * ts;
            let click = (-ts..across, -ts..across);
            (Just(p), any_desc(p), Just(ts), prop::collection::vec(click, 1..20))
        }),
    ) {
        let mut rust = RustSession::<Cube>::new(&p, &desc, tilesize);
        let mut c = CSession::new(CGame::cube(), &encode(&p), &desc, tilesize);
        prop_assert_eq!(Cube::compute_size(&p, tilesize, &rust.ui), c.size(tilesize));
        let left = Button::from_raw(0x200).expect("the left button");
        for (x, y) in clicks {
            let result = Cube::interpret_move(&rust.cur, &mut rust.ui, &rust.ds, x, y, left);
            let result = match result {
                MoveResult::Unused => CMoveResult::Unused,
                MoveResult::NoEffect => CMoveResult::NoEffect,
                MoveResult::UiUpdate => CMoveResult::UiUpdate,
                MoveResult::Move(mv) => CMoveResult::Move(common::encode::<Cube>(&mv)),
            };
            prop_assert_eq!(result, c.interpret(x, y, 0x200), "at ({}, {})", x, y);
        }
    }
}

/// Shortest solutions of generated puzzles.
const SOLUTIONS: &[(&str, &str, &str)] = &[
    ("t1x2", "4250,0", "LDRDL"),
    ("t1x2", "0498,3", "LDRRRL"),
    ("t2x2", "211400,6", "LLUDRDURRLRRR"),
    ("c2x4", "F9,5", "LUUDDDRULURU"),
    ("c2x4", "D7,2", "RULDRLDDRUU"),
    ("c3x3", "F48,6", "RRULULDRURLD"),
    ("c3x3", "CB8,3", "RDLRURDLUUL"),
    ("o2x1", "E9E0,11", "ULLLURRDLDURURRD"),
    ("o2x1", "A5E8,1", "RDLLLDURULLDRDRL"),
];

/// Winning, then rolling the blue solid on, which changes nothing.
#[test]
fn winning_matches_c() {
    let moves =
        |letters: &str| -> Vec<_> { letters.chars().map(|c| Step::Execute(c.into())).collect() };
    for &(id, desc, path) in SOLUTIONS {
        let mut pair = pair(&decode(id), desc, 48).expect("same start");
        let (last, before) = moves(path)
            .split_last()
            .map(|(l, b)| (l.clone(), b.to_vec()))
            .expect("moves");
        pair.run(&before).expect("same play");
        assert_eq!(
            Cube::status(&pair.rust.cur),
            GameStatus::Ongoing,
            "{id}:{desc}"
        );
        pair.run(&[last]).expect("same play");
        assert_eq!(Cube::status(&pair.rust.cur), GameStatus::Won, "{id}:{desc}");
        pair.run(&moves("LRUDLDRULRUD")).expect("same play");
        assert_eq!(Cube::status(&pair.rust.cur), GameStatus::Won, "{id}:{desc}");
    }
}

// ---------------------------------------------------------------------
// The mid-end: undo and redo animate too

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec![
            "c4x4#a", "c2x5#b", "t1x2#c", "t3x0#d", "o2x2#e", "i3x3#f", "i0x6#g",
        ]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    12 => 0x209..=0x20c,
                    4 => 0x4031..=0x4039,
                    8 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')]),
                ],
                prop::sample::select(vec![0.0_f32, 0.01, 0.05, 0.1, 0.2]),
            ),
            0..40,
        ),
    ) {
        let mut c = CMidend::new(CGame::cube(), b"frames", true);
        let mut r = Midend::<Cube>::new(b"frames", true, MidendOptions::default());
        prop_assert_eq!(c.game_id(id), Ok(()));
        prop_assert!(r.game_id(id).is_ok());
        c.new_game();
        r.new_game();
        prop_assert_eq!(r.size(400, 400, false, 1.0), c.size(400, 400, false, 1.0));
        for (button, dt) in script {
            r.process_key(0, 0, Button::from_raw(button).expect("a valid code"));
            c.process_key(0, 0, button);
            r.timer(dt);
            c.timer(dt);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            prop_assert_eq!(frame.to_string(), c.force_redraw(), "after {:#x} + {}", button, dt);
            prop_assert_eq!(Some(r.status_text()), c.status_text());
            let mut saved = Vec::new();
            r.serialise(&mut saved).expect("in memory");
            let c_saved = c.serialise();
            prop_assert_eq!(String::from_utf8_lossy(&saved), String::from_utf8_lossy(&c_saved));
        }
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["1", "4", "4"],
        ["0", "1", "2"],
        ["2", "3", "0"],
        ["3", "4", "2"],
        ["3", "1", "1"],
        ["1", "1", "9"],
        ["0", "-1", "9"],
        ["2", " 3x", "+2 or so"],
    ] {
        let mut c = CMidend::new(CGame::cube(), b"dialog", true);
        let mut r = Midend::<Cube>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let _ = match &item.value {
                ConfigValue::String(value) => writeln!(text, "{}|-|string|{value}", item.name),
                ConfigValue::Choices {
                    names, selected, ..
                } => {
                    writeln!(
                        text,
                        "{}|-|choices|{selected}|{}",
                        item.name,
                        names.join(",")
                    )
                }
                ConfigValue::Bool(_) => unreachable!("Cube has no tick boxes"),
            };
        }
        assert_eq!(Some(text), c.get_config(0));

        let mut items = config.items;
        for (item, v) in items.iter_mut().zip(values) {
            match &mut item.value {
                ConfigValue::Choices { selected, .. } => *selected = v.parse().expect("an index"),
                value => *value = ConfigValue::String(v.to_owned()),
            }
        }
        let r_ok = r
            .set_config(ConfigKind::Settings, &items)
            .map_err(|e| e.message().to_owned());
        assert_eq!(r_ok, c.set_config(0, &values), "{values:?}");
        if r_ok.is_ok() {
            r.new_game();
            c.new_game();
            assert_eq!(r.get_game_id(), c.get_game_id(), "{values:?}");
        }
    }
}
