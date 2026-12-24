//! Differential tests: the Rust `twiddle` module against C's
//! `twiddle.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random sizes, block
//!   sizes and options, give C's description.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * Play: random scripts of clicks, arrow and select keys, letters, keypad
//!   digits, solver calls and raw move strings, on generated and on
//!   arbitrary valid descriptions, compared step by step by the shared
//!   driver (`common/mod.rs`).
//! * Winning by playing a shuffle backwards, with C's completion flash.
//! * Both mid-ends, stopped in the middle of turns and of undoing and
//!   redoing them, and around Solve: the same frame, status and save file.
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
use puzzles_games::twiddle::{Move, Params, Twiddle};

/// C's index for each palette entry: the port gives the orientation
/// triangle, which C draws in `COL_LOWLIGHT_GENTLE`, an entry of its own
/// (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 5];

fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> String {
    let new = Twiddle::new_desc(p, &mut RandomState::new(seed), interactive);
    assert_eq!(new.aux, None, "Twiddle has no aux data");
    new.desc
}

/// Both sides on one puzzle. Animating Solve would turn whichever block
/// was turned last; the mid-end never does, so it is compared without.
fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<Twiddle>, TestCaseError> {
    let mut pair = Pair::with_c_colours(CGame::twiddle(), p, desc, tilesize, C_COLOURS)?;
    pair.animates = |mv| *mv != Move::Solve;
    Ok(pair)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Twiddle::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), Twiddle::encode_params(p, true)))
        .collect();
    assert_eq!(rust, CGame::twiddle().presets());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            "([0-9]{0,9}[xnrom +-]){0,5}[0-9]{0,9}([a-z,:#][a-z0-9,:#]{0,2})?",
            "[0-9]{1,2}(x[0-9]{1,2})?(n[0-9])?r?o?(m[0-9]{1,3})?",
        ],
        full: bool,
    ) {
        let c = CGame::twiddle();
        let mut p = Twiddle::default_params();
        Twiddle::decode_params(&mut p, &s);
        prop_assert_eq!(Twiddle::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Twiddle::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Blocks up to `max_n` in grids up to `extra` tiles larger; half with 1 to
/// 40 shuffling moves.
fn any_params(max_n: i32, extra: i32) -> impl Strategy<Value = Params> {
    (
        2..=max_n,
        0..=extra,
        0..=extra,
        any::<(bool, bool)>(),
        prop_oneof![Just(0), 1..=40_i32],
    )
        .prop_map(|(n, w, h, (rowsonly, orientable), movetarget)| Params {
            w: n + w,
            h: n + h,
            n,
            rowsonly,
            orientable,
            movetarget,
        })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    let c = CGame::twiddle();
    for (_, p) in Twiddle::presets().presets() {
        let encoded = Twiddle::encode_params(p, true);
        for seed in 0..50 {
            let seed = format!("{seed}");
            let (c_desc, _) = c.new_desc(&encoded, seed.as_bytes(), true);
            assert_eq!(
                rust_desc(p, seed.as_bytes(), true),
                c_desc,
                "{encoded}#{seed}"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(5, 4),
        seed in seed(),
        interactive: bool,
    ) {
        let encoded = Twiddle::encode_params(&p, true);
        let (c_desc, _) = CGame::twiddle().new_desc(&encoded, &seed, interactive);
        prop_assert_eq!(rust_desc(&p, &seed, interactive), c_desc);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(3, 1),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec!['0', '9', ',', ' ', 'x', 'u', 'l']),
    ) {
        let mut desc = rust_desc(&p, &seed, false);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Twiddle::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let encoded = Twiddle::encode_params(&p, true);
        prop_assert_eq!(rust, CGame::twiddle().validate_desc(&encoded, &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0x1000, 0x2000, 0x3000, 0x4000]);
    let arrows = (0x209..=0x20c, mods.clone()).prop_map(|(b, m)| b | m);
    let select = (0x20d..=0x20e, mods.clone()).prop_map(|(b, m)| b | m);
    let letters =
        (prop::sample::select(b"abcdeABCDE".to_vec()), mods).prop_map(|(b, m)| i32::from(b) | m);
    let digits = (
        b'0'..=b'9',
        prop::sample::select(vec![0, 0x4000, 0x4000, 0x5000, 0x6000]),
    )
        .prop_map(|(b, m)| i32::from(b) | m);
    prop_oneof![
        6 => arrows,
        4 => select,
        6 => prop::sample::select(vec![0x200, 0x202]),
        1 => 0x200..=0x208,
        2 => letters,
        3 => digits,
    ]
}

fn steps(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let ts = tilesize;
    let point = (-ts..ts * (p.w + 2), -ts..ts * (p.h + 2));
    let input = (point, button()).prop_map(|((x, y), button)| Step::Input { x, y, button });
    let dir = prop_oneof![4 => -1..=1_i32, 2 => -9..=9_i32, 1 => any::<i32>()];
    let turn = (
        -1..=p.w - p.n + 1,
        -1..=p.h - p.n + 1,
        "[ +]?",
        dir,
        "[ ,x]?",
    )
        .prop_map(|(x, y, space, dir, junk)| {
            let sign = if dir < 0 { "" } else { &space };
            Step::Execute(format!("M{x},{y},{sign}{dir}{junk}"))
        });
    let junk = "[MSx0-9, +-]{0,7}".prop_map(Step::Execute);
    let step = prop_oneof![
        20 => input,
        1 => Just(Step::Solve),
        4 => turn,
        1 => junk,
    ];
    prop::collection::vec(step, 0..50)
}

/// A generated description, or any valid one: repeated and huge numbers,
/// and tiles on their side.
///
/// Numbers stay below `i32::MAX`: C's `atoi` differs between systems above
/// it, and at it a tile on its side packs to -1, C's mark for a square not
/// drawn yet, which C then paints again on every redraw.
fn desc(p: Params) -> impl Strategy<Value = String> {
    let number = prop_oneof![8 => 0..30_i32, 1 => 0..i32::MAX];
    let letter = prop::sample::select(vec!['u', 'l', 'd', 'r']);
    let tiles = prop::collection::vec((number, letter), (p.w * p.h) as usize);
    let arbitrary = tiles.prop_map(move |tiles| {
        let mut out = String::new();
        for (number, letter) in tiles {
            let _ = write!(out, "{number}");
            out.push(if p.orientable { letter } else { ',' });
        }
        if !p.orientable {
            out.pop();
        }
        out
    });
    prop_oneof![3 => seed().prop_map(move |s| rust_desc(&p, &s, true)), 1 => arbitrary]
}

fn game() -> impl Strategy<Value = (Params, String, i32, Vec<Step>)> {
    (any_params(4, 3), 1..=64_i32)
        .prop_flat_map(|(p, tilesize)| (Just(p), desc(p), Just(tilesize), steps(p, tilesize)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn play_matches((p, desc, tilesize, steps) in game()) {
        pair(&p, &desc, tilesize)?.run(&steps)?;
    }
}

/// Clicks that undo a shuffle by hand finish the puzzle, with the flash.
#[test]
fn winning_by_clicks_matches_c() {
    // The first block turned left, then the last one right.
    for (id, desc) in [
        ("3x3n2", "2,5,3,1,8,4,7,9,6"),
        ("3x3n2om2", "2l5l3u1l8r4u7u9r6r"),
    ] {
        let mut p = Twiddle::default_params();
        Twiddle::decode_params(&mut p, id);
        let mut pair = pair(&p, desc, 48).expect("same start");
        // At 48 pixels, square (x, y) starts at (24 + 48x, 24 + 48y), so
        // the two blocks' centres are at 72 and 120.
        let click = |at: i32, button: i32| Step::Input {
            x: at,
            y: at,
            button,
        };
        pair.run(&[click(120, 0x200), click(72, 0x202)])
            .expect("same play");
        assert_eq!(Twiddle::status(&pair.rust.cur), GameStatus::Won, "{id}");
        // And on from there, past the end.
        pair.run(&[click(72, 0x200), Step::Solve, click(72, 0x200)])
            .expect("same play");
    }
}

// ---------------------------------------------------------------------
// The mid-end: undo and redo animate too

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec!["2x2#a", "3x3o#b", "3x4rm5#c", "4x4n3o#d", "6x5n4#e"]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    4 => 0x209..=0x20c,
                    6 => prop::sample::select(vec![0x20d, 0x20e]),
                    5 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')]),
                    1 => Just(Button::new(ButtonKind::Ui(UiAction::Solve)).to_raw()),
                ],
                prop::sample::select(vec![0.0_f32, 0.01, 0.05, 0.1, 0.2, 0.5]),
            ),
            0..40,
        ),
    ) {
        let mut c = CMidend::new(CGame::twiddle(), b"frames", true);
        let mut r = Midend::<Twiddle>::new(b"frames", true, MidendOptions::default());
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
        ["5", "3", "2", "0", "0", "0"],
        ["3", "6", "3", "1", "1", "12"],
        ["4", "4", "1", "0", "0", "0"],
        ["3", "4", "4", "0", "1", "0"],
        ["4", "3", "4", "0", "1", "0"],
        ["4", "4", "2", "0", "0", "-1"],
        ["99999", "99999", "2", "0", "0", "0"],
        [" 4x", "+3", "2n", "1", "0", "7 moves"],
    ] {
        let mut c = CMidend::new(CGame::twiddle(), b"dialog", true);
        let mut r = Midend::<Twiddle>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let value = match &item.value {
                ConfigValue::String(v) => format!("string|{v}"),
                ConfigValue::Bool(b) => format!("bool|{}", u8::from(*b)),
                ConfigValue::Choices { .. } => panic!("Twiddle has no menus"),
            };
            let _ = writeln!(text, "{}|-|{value}", item.name);
        }
        assert_eq!(Some(text), c.get_config(0));

        let mut items = config.items;
        for (item, v) in items.iter_mut().zip(values) {
            item.value = match item.value {
                ConfigValue::Bool(_) => ConfigValue::Bool(v == "1"),
                _ => ConfigValue::String(v.to_owned()),
            };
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
