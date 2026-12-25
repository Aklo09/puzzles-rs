//! Differential tests: the Rust `samegame` module against C's `samegame.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random sizes and colour
//!   counts, soluble and random, give C's description.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * Play: random scripts of clicks, arrow and select keys and raw move
//!   strings, on generated and on arbitrary valid descriptions, compared
//!   step by step by the shared driver (`common/mod.rs`).
//! * Clearing the grid and getting stuck by mouse and by keyboard, with
//!   C's flash.
//! * Both mid-ends, with undo and redo, stopped anywhere in the flash: the
//!   same frame, status bar and save file.
//! * The Custom dialog through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend};
use common::{CColours, Pair, Step};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameStatus};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::samegame::{Params, SameGame};

/// C's index for each palette entry: the port gives the cursor, which C
/// draws in `COL_HIGHLIGHT`, or in `COL_LOWLIGHT` on a selected square, an
/// entry per kind of square (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 12, 12, 13];

const LEFT_BUTTON: i32 = 0x200;
const RIGHT_BUTTON: i32 = 0x202;
const UP: i32 = 0x209;
const RIGHT: i32 = 0x20c;
const SELECT: i32 = 0x20d;
const SELECT2: i32 = 0x20e;

fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> String {
    let new = SameGame::new_desc(p, &mut RandomState::new(seed), interactive);
    assert_eq!(new.aux, None, "Same Game has no aux data");
    new.desc
}

fn params(id: &str) -> Params {
    let mut p = SameGame::default_params();
    SameGame::decode_params(&mut p, id);
    p
}

fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<SameGame>, TestCaseError> {
    Pair::with_c_colours(CGame::samegame(), p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = SameGame::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), SameGame::encode_params(p, true)))
        .collect();
    assert_eq!(rust, CGame::samegame().presets());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            // Digit runs that fit an int: beyond it C's `atoi` differs between
            // systems (Windows saturates, Linux and macOS truncate).
            "([0-9]{0,9}[xcsr +-]){0,6}[0-9]{0,9}([a-z,:#][a-z0-9,:#]{0,2})?",
            "[0-9]{1,2}(x[0-9]{1,2})?(c[0-9]{1,2})?(s[0-9])?r?",
            "[1-4]x[1-4]c[1-9]s[12]r?",
        ],
        full: bool,
    ) {
        let c = CGame::samegame();
        let p = params(&s);
        prop_assert_eq!(SameGame::encode_params(&p, full), c.encode_params(&s, full));
        let rust = SameGame::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Valid parameters up to `max` squares a side.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max, 2..=9_i32, 1..=2_i32, any::<bool>())
        .prop_map(|(w, h, colours, score_offset, soluble)| Params {
            w,
            h,
            colours,
            score_offset,
            soluble,
        })
        .prop_filter("valid", |p| SameGame::validate_params(p, true).is_ok())
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    std::thread::scope(|scope| {
        for (_, &p) in SameGame::presets().presets() {
            scope.spawn(move || {
                for soluble in [true, false] {
                    let p = Params { soluble, ..p };
                    let encoded = SameGame::encode_params(&p, true);
                    for seed in 0..50 {
                        let seed = format!("{seed}");
                        let (c_desc, _) =
                            CGame::samegame().new_desc(&encoded, seed.as_bytes(), true);
                        assert_eq!(
                            rust_desc(&p, seed.as_bytes(), true),
                            c_desc,
                            "{encoded}#{seed}"
                        );
                    }
                }
            });
        }
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(10),
        seed in seed(),
        interactive: bool,
    ) {
        let encoded = SameGame::encode_params(&p, true);
        let (c_desc, _) = CGame::samegame().new_desc(&encoded, &seed, interactive);
        prop_assert_eq!(rust_desc(&p, &seed, interactive), c_desc);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(4),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        ch in prop::sample::select(vec!['0', '1', '9', ',', ' ', 'a', '-', 'é']),
        // In place of a comma it joins the digits on both sides, and has to
        // fit an int even then (see the parameters above).
        number in prop::sample::select(vec!["10", "007", "257", "9999999"]),
    ) {
        let mut desc = rust_desc(&p, &seed, false);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            3 if at < desc.len() => desc.replace_range(at..=at, number),
            _ => {}
        }
        let rust = SameGame::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let encoded = SameGame::encode_params(&p, true);
        prop_assert_eq!(rust, CGame::samegame().validate_desc(&encoded, &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x2000, 0x4000]);
    let arrows = (UP..=RIGHT, mods.clone()).prop_map(|(b, m)| b | m);
    let select = (SELECT..=SELECT2, mods).prop_map(|(b, m)| b | m);
    prop_oneof![
        5 => arrows,
        8 => select,
        2 => Just(RIGHT_BUTTON),
        1 => 0x200..=0x208,
        1 => prop::sample::select(b"1aM ".to_vec()).prop_map(i32::from),
    ]
}

fn steps(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Vec<Step>>> {
    let ts = tilesize;
    let point = (-ts..ts * (p.w + 2), -ts..ts * (p.h + 2));
    let input = |(x, y): (i32, i32), button| Step::Input { x, y, button };
    // Two clicks in one place remove a group.
    let clicks =
        (point.clone(), 1..=2_usize).prop_map(move |(at, n)| vec![input(at, LEFT_BUTTON); n]);
    let other = (point, button()).prop_map(move |(at, b)| vec![input(at, b)]);
    // Any squares, repeated ones and none included.
    let squares = "M([0-9]{1,2},){0,4}([0-9]{1,2})?";
    let junk = "[Mx0-9, +-]{0,7}";
    let raw = prop_oneof![3 => squares, 1 => junk].prop_map(|text| vec![Step::Execute(text)]);
    let solve = Just(vec![Step::Solve]);
    let step = prop_oneof![20 => clicks, 20 => other, 4 => raw, 1 => solve];
    prop::collection::vec(step, 0..50)
}

/// A generated description, or any valid one, with squares in mid-air.
fn desc(p: Params) -> impl Strategy<Value = String> {
    let arbitrary =
        prop::collection::vec(0..=p.colours, (p.w * p.h) as usize).prop_map(|squares| {
            let squares: Vec<_> = squares.iter().map(ToString::to_string).collect();
            squares.join(",")
        });
    prop_oneof![3 => seed().prop_map(move |s| rust_desc(&p, &s, true)), 1 => arbitrary]
}

fn game() -> impl Strategy<Value = (Params, String, i32, Vec<Vec<Step>>)> {
    // Few colours make large groups, which end games sooner.
    let few = any_params(6).prop_map(|p| Params {
        colours: p.colours.min(3),
        ..p
    });
    (prop_oneof![any_params(7), few], 1..=80_i32)
        .prop_flat_map(|(p, tilesize)| (Just(p), desc(p), Just(tilesize), steps(p, tilesize)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn play_matches((p, desc, tilesize, script) in game()) {
        pair(&p, &desc, tilesize)?.run(&script.concat())?;
    }
}

/// Clearing the grid and getting stuck, by mouse and by keyboard.
#[test]
fn endings_match_c() {
    let input = |x: i32, y: i32, button| Step::Input {
        // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
        x: 32 + 32 * x,
        y: 32 + 32 * y,
        button,
    };
    let by_mouse = [(1, 1), (0, 1)].map(|(x, y)| vec![input(x, y, LEFT_BUTTON); 2]);
    let by_keyboard = [UP, RIGHT, SELECT, SELECT, SELECT2, SELECT].map(|b| vec![input(0, 0, b)]);
    for (desc, status) in [
        ("1,2,1,1,2,1", GameStatus::Won),
        ("1,2,3,1,2,1", GameStatus::Ongoing),
    ] {
        for script in [&by_mouse[..], &by_keyboard[..]] {
            let mut pair = pair(&params("3x2"), desc, 32).expect("same start");
            pair.run(&script.concat()).expect("same play");
            assert_eq!(SameGame::status(&pair.rust.cur), status, "{desc}");
            // And on from there, past the end.
            pair.run(&[input(0, 1, LEFT_BUTTON), input(0, 0, SELECT), Step::Solve])
                .expect("same play");
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end: the flash and the selection, over undo and redo

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec![
            "5x5c3s2#a", "4x3c3s1#b", "6x4c2s2r#c", "3x2:1,2,1,1,2,1", "4x1:1,1,2,2",
            "3x2:0,1,0,2,0,2",
        ]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    8 => Just(LEFT_BUTTON),
                    2 => Just(RIGHT_BUTTON),
                    3 => UP..=RIGHT,
                    8 => Just(SELECT),
                    1 => Just(SELECT2),
                    4 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')]),
                ],
                (0..6_i32, 0..5_i32),
                prop::sample::select(vec![0.0_f32, 0.05, 0.1, 0.13, 0.2]),
            ),
            0..60,
        ),
    ) {
        let mut c = CMidend::new(CGame::samegame(), b"frames", true);
        let mut r = Midend::<SameGame>::new(b"frames", true, MidendOptions::default());
        prop_assert_eq!(c.game_id(id), Ok(()));
        prop_assert!(r.game_id(id).is_ok());
        c.new_game();
        r.new_game();
        prop_assert_eq!(r.size(400, 400, false, 1.0), c.size(400, 400, false, 1.0));
        // Near enough to the tile size to hit every square.
        let ts = r.size(400, 400, false, 1.0).0 / (r.params().w + 1);
        for (button, (x, y), dt) in script {
            let (px, py) = (ts + x * ts, ts + y * ts);
            let b = Button::from_raw(button).expect("scripts use valid codes");
            r.process_key(px, py, b);
            c.process_key(px, py, button);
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
        ["7", "4", "3", "1", "1"],
        ["4", "7", "9", "0", "1"],
        ["5", "5", "2", "0", "0"],
        ["5", "5", "2", "0", "1"],
        ["3", "3", "5", "1", "0"],
        ["1", "1", "3", "1", "1"],
        ["4", "4", "10", "1", "1"],
        ["-2", "0", "3", "1", "1"],
        [" 5x", "+7", "4c", "1", "0"],
    ] {
        let mut c = CMidend::new(CGame::samegame(), b"dialog", true);
        let mut r = Midend::<SameGame>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let value = match &item.value {
                ConfigValue::String(v) => format!("string|{v}"),
                ConfigValue::Choices {
                    names, selected, ..
                } => format!("choices|{selected}|{}", names.join(",")),
                ConfigValue::Bool(v) => format!("bool|{}", i32::from(*v)),
            };
            let _ = writeln!(text, "{}|-|{value}", item.name);
        }
        assert_eq!(Some(text), c.get_config(0));

        let mut items = config.items;
        for (item, v) in items.iter_mut().zip(values) {
            match &mut item.value {
                ConfigValue::Choices { selected, .. } => *selected = v.parse().unwrap(),
                ConfigValue::Bool(value) => *value = v == "1",
                ConfigValue::String(value) => v.clone_into(value),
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
