//! Differential tests: the Rust `sixteen` module against C's
//! `sixteen.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random sizes with and
//!   without a number of shuffling moves, give C's description.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * Play: random scripts of clicks on and around the arrows, arrow keys
//!   (with Ctrl and Shift), select keys, keypad digits, solver calls and
//!   raw move strings, compared step by step by the shared driver
//!   (`common/mod.rs`).
//! * Winning by playing a shuffle backwards, with C's completion flash.
//! * Both mid-ends, stopped in the middle of slides and of undoing and
//!   redoing them: the same frame, status and save file.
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
use puzzles_games::sixteen::{Move, Params, Sixteen};

/// C's index for each palette entry: the port gives the arrows and the
/// cursor, which C draws in the bevel and text colours, entries of their
/// own (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 3, 1, 2, 3, 1];

fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> String {
    let new = Sixteen::new_desc(p, &mut RandomState::new(seed), interactive);
    assert_eq!(new.aux, None, "Sixteen has no aux data");
    new.desc
}

/// Both sides on one puzzle. C asserts while animating a jump: Solve, and
/// slides by several squares. Its mid-end never animates the first, and
/// only hand-edited files hold the second; so those moves are compared
/// without their animation.
fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<Sixteen>, TestCaseError> {
    let mut pair = Pair::with_c_colours(CGame::sixteen(), p, desc, tilesize, C_COLOURS)?;
    pair.animates = |mv| matches!(mv, Move::Slide { by: -1..=1, .. });
    Ok(pair)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Sixteen::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), Sixteen::encode_params(p, true)))
        .collect();
    assert_eq!(rust, CGame::sixteen().presets());
}

proptest! {
    #[test]
    fn params_decode_encode_validate_match(
        s in "([0-9]{0,9}[xm +-]){0,3}[0-9]{0,9}([a-z,:#][a-z0-9,:#]{0,2})?",
        full: bool,
    ) {
        let c = CGame::sixteen();
        let mut p = Sixteen::default_params();
        Sixteen::decode_params(&mut p, &s);
        prop_assert_eq!(Sixteen::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Sixteen::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Sizes up to `max`; half with 1 to 40 shuffling moves.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (2..=max, 2..=max, prop_oneof![Just(0), 1..=40_i32]).prop_map(|(w, h, movetarget)| Params {
        w,
        h,
        movetarget,
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    let c = CGame::sixteen();
    for (_, p) in Sixteen::presets().presets() {
        let encoded = Sixteen::encode_params(p, true);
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
        p in any_params(10),
        seed in seed(),
        interactive: bool,
    ) {
        let encoded = Sixteen::encode_params(&p, true);
        let (c_desc, _) = CGame::sixteen().new_desc(&encoded, &seed, interactive);
        prop_assert_eq!(rust_desc(&p, &seed, interactive), c_desc);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(4),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec!['0', '1', '9', ',', ' ', 'x']),
    ) {
        let mut desc = rust_desc(&p, &seed, false);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Sixteen::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let encoded = Sixteen::encode_params(&p, true);
        prop_assert_eq!(rust, CGame::sixteen().validate_desc(&encoded, &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0x1000, 0x2000, 0x3000]);
    let arrows = (0x209..=0x20c, mods).prop_map(|(b, m)| b | m);
    let keypad = (
        b'0'..=b'9',
        prop::sample::select(vec![0x4000, 0x5000, 0x6000]),
    )
        .prop_map(|(b, m)| i32::from(b) | m);
    prop_oneof![
        8 => arrows,
        3 => prop::sample::select(vec![0x20d, 0x20e]),
        4 => prop::sample::select(vec![0x200, 0x202]),
        1 => 0x200..=0x208,
        1 => keypad,
        1 => prop::sample::select(vec![0x1200, 0x120d, 0x220e, i32::from(b'a'), i32::from(b'1')]),
    ]
}

/// A point, usually on an arrow.
fn point(w: i32, h: i32, ts: i32) -> impl Strategy<Value = (i32, i32)> {
    let anywhere = (-ts..ts * (w + 3), -ts..ts * (h + 3));
    let at_side = (prop::bool::ANY, 0..ts, 0..ts * h)
        .prop_map(move |(right, x, y)| (if right { ts * (w + 1) } else { 0 } + x, ts + y));
    let above_or_below = (prop::bool::ANY, 0..ts * w, 0..ts)
        .prop_map(move |(below, x, y)| (ts + x, if below { ts * (h + 1) } else { 0 } + y));
    prop_oneof![1 => anywhere, 2 => at_side, 2 => above_or_below]
}

fn steps(w: i32, h: i32, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let input =
        (point(w, h, tilesize), button()).prop_map(|((x, y), button)| Step::Input { x, y, button });
    let by = -h.max(w) - 1..=h.max(w) + 1;
    let slide = ("[RC]", -1..=w.max(h), "[ +]?", by, "[ ,x]?")
        .prop_map(|(line, i, sign, by, junk)| Step::Execute(format!("{line}{i},{sign}{by}{junk}")));
    let junk = "[RCSx0-9, +-]{0,6}".prop_map(Step::Execute);
    let step = prop_oneof![
        20 => input,
        1 => Just(Step::Solve),
        3 => slide,
        1 => junk,
    ];
    prop::collection::vec(step, 0..60)
}

fn game() -> impl Strategy<Value = (Params, Vec<u8>, i32, Vec<Step>)> {
    (any_params(5), seed(), 1..=64_i32).prop_flat_map(|(p, seed, tilesize)| {
        (
            Just(p),
            Just(seed),
            Just(tilesize),
            steps(p.w, p.h, tilesize),
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn play_matches((p, seed, tilesize, steps) in game()) {
        let desc = rust_desc(&p, &seed, true);
        pair(&p, &desc, tilesize)?.run(&steps)?;
    }
}

/// Slides played forwards from the solved position and then undone by the
/// opposite clicks finish the puzzle, with the flash.
#[test]
fn winning_by_clicks_matches_c() {
    let ts = 48;
    for (w, h, target) in [(2, 2, ""), (3, 3, ""), (5, 4, ""), (4, 3, "m7")] {
        let mut p = Sixteen::default_params();
        Sixteen::decode_params(&mut p, &format!("{w}x{h}{target}"));
        // The first row slid right, then the last column down.
        let at = |x: i32, y: i32| (y * w + x + 1).to_string();
        let mut rows: Vec<Vec<String>> =
            (0..h).map(|y| (0..w).map(|x| at(x, y)).collect()).collect();
        rows[0].rotate_right(1);
        let last = w as usize - 1;
        let column: Vec<String> = rows.iter().map(|r| r[last].clone()).collect();
        for (y, row) in rows.iter_mut().enumerate() {
            row[last].clone_from(&column[(y + column.len() - 1) % column.len()]);
        }
        let desc = rows.concat().join(",");

        let mut pair = pair(&p, &desc, ts).expect("same start");
        let mid = ts / 2;
        let click = |x: i32, y: i32, button: i32| Step::Input { x, y, button };
        pair.run(&[
            // The arrow above the last column, then the one right of the
            // first row with the right button, which reverses it.
            click(ts * w + mid, mid, 0x200),
            click(ts * (w + 1) + mid, ts + mid, 0x202),
        ])
        .expect("same play");
        assert_eq!(Sixteen::status(&pair.rust.cur), GameStatus::Won, "{desc}");
        // And on from there, past the end.
        pair.run(&[
            click(mid, ts + mid, 0x200),
            Step::Solve,
            click(mid, ts + mid, 0x200),
        ])
        .expect("same play");
    }
}

// ---------------------------------------------------------------------
// The mid-end: undo and redo animate too

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec!["2x2#a", "2x3#b", "3x2m5#c", "4x4#d", "5x3#e"]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    4 => (0x209..=0x20c, prop::sample::select(vec![0, 0x1000, 0x2000]))
                        .prop_map(|(b, m)| b | m),
                    1 => prop::sample::select(vec![0x20d, 0x20e]),
                    3 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')]),
                ],
                prop::sample::select(vec![0.0_f32, 0.01, 0.05, 0.1, 0.2, 0.5]),
            ),
            0..40,
        ),
    ) {
        let mut c = CMidend::new(CGame::sixteen(), b"frames", true);
        let mut r = Midend::<Sixteen>::new(b"frames", true, MidendOptions::default());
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
        ["5", "3", "0"],
        ["3", "6", "12"],
        ["1", "4", "0"],
        ["4", "4", "-1"],
        ["99999", "99999", "0"],
        [" 4x", "+3", "7 moves"],
    ] {
        let mut c = CMidend::new(CGame::sixteen(), b"dialog", true);
        let mut r = Midend::<Sixteen>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let value = item.as_str().expect("text");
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
