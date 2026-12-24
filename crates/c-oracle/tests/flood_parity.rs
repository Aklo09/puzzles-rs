//! Differential tests: the Rust `flood` module against C's `flood.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random sizes, colour
//!   counts and leniencies, give C's description, whose move limit is what
//!   the solver needed.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * Play: random scripts of clicks, arrow and select keys, solver calls
//!   and raw move strings, on generated and on arbitrary valid
//!   descriptions, compared step by step by the shared driver
//!   (`common/mod.rs`).
//! * Winning and losing by clicks, with C's two flashes.
//! * Both mid-ends, following a solution with undo and redo, stopped
//!   anywhere in the flashes: the same frame, status and save file.
//! * The Custom dialog through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend};
use common::{CColours, Pair, Step};
use proptest::prelude::*;
use puzzles_core::button::{Button, ButtonKind, UiAction};
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameStatus};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::flood::{Flood, Params};

/// C's index for each palette entry: the port gives the cursor and the dot
/// on the solution's next squares, which C draws in `COL_SEPARATOR`,
/// entries of their own (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 1, 1];

fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> String {
    let new = Flood::new_desc(p, &mut RandomState::new(seed), interactive);
    assert_eq!(new.aux, None, "Flood has no aux data");
    new.desc
}

fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<Flood>, TestCaseError> {
    Pair::with_c_colours(CGame::flood(), p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Flood::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), Flood::encode_params(p, true)))
        .collect();
    assert_eq!(rust, CGame::flood().presets());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            "([0-9]{0,9}[xcm +-]){0,5}[0-9]{0,9}([a-z,:#][a-z0-9,:#]{0,2})?",
            "[0-9]{1,2}(x[0-9]{1,2})?(c[0-9]{1,2})?(m[0-9]{1,3})?",
        ],
        full: bool,
    ) {
        let c = CGame::flood();
        let mut p = Flood::default_params();
        Flood::decode_params(&mut p, &s);
        prop_assert_eq!(Flood::encode_params(&p, full), c.encode_params(&s, full));
        // Beyond this, C's first check overflows a signed product.
        if p.w.checked_mul(p.h).is_some() {
            let rust = Flood::validate_params(&p, full).map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, c.validate_params(&s, full));
        }
    }
}

/// Grids up to `max` squares a side.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max, 3..=10_i32, 0..=6_i32)
        .prop_filter("at least two squares", |&(w, h, _, _)| w * h >= 2)
        .prop_map(|(w, h, colours, leniency)| Params {
            w,
            h,
            colours,
            leniency,
        })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    // A thread per preset: the solver makes this the slowest test here.
    std::thread::scope(|scope| {
        for (_, &p) in Flood::presets().presets() {
            scope.spawn(move || {
                let encoded = Flood::encode_params(&p, true);
                for seed in 0..20 {
                    let seed = format!("{seed}");
                    let (c_desc, _) = CGame::flood().new_desc(&encoded, seed.as_bytes(), true);
                    assert_eq!(
                        rust_desc(&p, seed.as_bytes(), true),
                        c_desc,
                        "{encoded}#{seed}"
                    );
                }
            });
        }
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(10),
        seed in seed(),
        interactive: bool,
    ) {
        let encoded = Flood::encode_params(&p, true);
        let (c_desc, _) = CGame::flood().new_desc(&encoded, &seed, interactive);
        prop_assert_eq!(rust_desc(&p, &seed, interactive), c_desc);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(4),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec!['0', '9', ',', ' ', 'a', 'A', 'Z', '-', 'é']),
    ) {
        let mut desc = rust_desc(&p, &seed, false);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Flood::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let encoded = Flood::encode_params(&p, true);
        prop_assert_eq!(rust, CGame::flood().validate_desc(&encoded, &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x2000, 0x4000]);
    let arrows = (0x209..=0x20c, mods.clone()).prop_map(|(b, m)| b | m);
    let select = (0x20d..=0x20e, mods).prop_map(|(b, m)| b | m);
    prop_oneof![
        6 => arrows,
        8 => select,
        8 => Just(0x200),
        1 => 0x200..=0x208,
        1 => prop::sample::select(b"1aM ".to_vec()).prop_map(i32::from),
    ]
}

fn steps(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let ts = tilesize;
    let point = (-ts..ts * (p.w + 2), -ts..ts * (p.h + 2));
    let input = (point, button()).prop_map(|((x, y), button)| Step::Input { x, y, button });
    let fill = "M[ +]?[0-9]{1,2}[ ,x]?".prop_map(Step::Execute);
    // C keeps each colour in a signed `char`, so numbers wrap at 256.
    let path = "S([0-9]|25[5-9]|[0-9]{0,3})(,[0-9]{0,2}){0,4}".prop_map(Step::Execute);
    let junk = "[MSx0-9, +-]{0,7}".prop_map(Step::Execute);
    let step = prop_oneof![
        20 => input,
        2 => Just(Step::Solve),
        2 => fill,
        2 => path,
        1 => junk,
    ];
    prop::collection::vec(step, 0..50)
}

/// A generated description, or any valid one that isn't a single colour:
/// for that one, C's Solve reads memory it never wrote.
fn desc(p: Params) -> impl Strategy<Value = String> {
    let limit = prop_oneof![
        1 => Just(String::new()),
        6 => (0..20_i32).prop_map(|n| n.to_string()),
        1 => (0..=i32::MAX).prop_map(|n| n.to_string()),
    ];
    let squares = prop::collection::vec(0..10_u8, (p.w * p.h) as usize)
        .prop_filter("more than one colour", |s| s.iter().any(|&c| c != s[0]));
    let arbitrary = (squares, limit).prop_map(|(squares, limit)| {
        let squares: String = squares.iter().map(ToString::to_string).collect();
        format!("{squares},{limit}")
    });
    prop_oneof![3 => seed().prop_map(move |s| rust_desc(&p, &s, true)), 1 => arbitrary]
}

fn game() -> impl Strategy<Value = (Params, String, i32, Vec<Step>)> {
    (any_params(6), 1..=80_i32)
        .prop_flat_map(|(p, tilesize)| (Just(p), desc(p), Just(tilesize), steps(p, tilesize)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn play_matches((p, desc, tilesize, steps) in game()) {
        pair(&p, &desc, tilesize)?.run(&steps)?;
    }
}

/// A grid of one colour from the start isn't complete until a move is made,
/// which only a move string can do.
#[test]
fn starting_with_one_colour_matches_c() {
    let mut p = Flood::default_params();
    Flood::decode_params(&mut p, "3x2");
    let mut pair = pair(&p, "444444,3", 32).expect("same start");
    let text = |s: &str| Step::Execute(s.to_owned());
    pair.run(&[
        Step::Input {
            x: 60,
            y: 20,
            button: 0x200,
        },
        text("S1,2"),
        text("M1"),
        text("M2"),
    ])
    .expect("same play");
    assert_eq!(Flood::status(&pair.rust.cur), GameStatus::Won);
}

/// Clicks that finish the grid, within the limit and beyond it.
#[test]
fn winning_and_losing_by_clicks_match_c() {
    for (limit, status) in [
        (2, GameStatus::Won),
        (3, GameStatus::Won),
        (1, GameStatus::Lost),
    ] {
        let mut p = Flood::default_params();
        Flood::decode_params(&mut p, "3x3");
        let mut pair = pair(&p, &format!("001011122,{limit}"), 32).expect("same start");
        // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
        let click = |x: i32, y: i32| Step::Input {
            x: 32 + 32 * x,
            y: 32 + 32 * y,
            button: 0x200,
        };
        pair.run(&[click(2, 0), click(2, 2)]).expect("same play");
        assert_eq!(Flood::status(&pair.rust.cur), status, "limit {limit}");
        // And on from there, past the end.
        pair.run(&[click(0, 0), Step::Solve]).expect("same play");
    }
}

// ---------------------------------------------------------------------
// The mid-end: the flashes, and a solution kept over undo and redo

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec![
            "2x2c3m0#a", "4x3c4m1#b", "5x5c6m0#c", "3x4:012012120120,2", "6x1:012345,5",
        ]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    3 => 0x209..=0x20c,
                    2 => Just(0x20d),
                    10 => Just(0x20e),
                    4 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')]),
                    3 => Just(Button::new(ButtonKind::Ui(UiAction::Solve)).to_raw()),
                ],
                prop::sample::select(vec![0.0_f32, 0.02, 0.05, 0.1, 0.2, 0.5]),
            ),
            0..40,
        ),
    ) {
        let mut c = CMidend::new(CGame::flood(), b"frames", true);
        let mut r = Midend::<Flood>::new(b"frames", true, MidendOptions::default());
        prop_assert_eq!(c.game_id(id), Ok(()));
        prop_assert!(r.game_id(id).is_ok());
        c.new_game();
        r.new_game();
        prop_assert_eq!(r.size(400, 400, false, 1.0), c.size(400, 400, false, 1.0));
        for (button, dt) in script {
            let b = Button::from_raw(button).expect("scripts use valid codes");
            r.process_key(0, 0, b);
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
        ["5", "3", "4", "0"],
        ["3", "6", "10", "12"],
        ["1", "1", "4", "0"],
        ["-2", "-3", "4", "0"],
        ["4", "4", "2", "0"],
        ["4", "4", "11", "0"],
        ["4", "4", "3", "-1"],
        [" 4x", "+3", "5c", "7 moves"],
    ] {
        let mut c = CMidend::new(CGame::flood(), b"dialog", true);
        let mut r = Midend::<Flood>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let ConfigValue::String(value) = &item.value else {
                panic!("Flood has only text fields");
            };
            let _ = writeln!(text, "{}|-|string|{value}", item.name);
        }
        assert_eq!(Some(text), c.get_config(0));

        let mut items = config.items;
        for (item, v) in items.iter_mut().zip(values) {
            item.value = ConfigValue::String(v.to_owned());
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
