//! Differential tests: the Rust `blackbox` module against C's
//! `blackbox.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random sizes and ball
//!   counts, give C's description.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * Every check of every layout of a small box: the laser it shows, or
//!   the balls and the lasers that tell.
//! * Play: random scripts of clicks, arrow and select keys and raw move
//!   strings, on generated descriptions and on any valid one, compared
//!   step by step by the shared driver (`common/mod.rs`).
//! * Winning by mouse and by keyboard, with C's flash.
//! * Both mid-ends, with undo and redo, stopped anywhere in the flash or
//!   while a laser is highlighted: the same frame, status bar and save
//!   file.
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
use puzzles_core::misc::{bytes_to_hex, obfuscate_bitmap};
use puzzles_core::random::RandomState;
use puzzles_games::blackbox::{BlackBox, Params};

/// C's index for each palette entry: the port gives the cursor on an arena
/// square and on a ball, C's `COL_CURSOR`, and the cross, C's `COL_WRONG`,
/// entries of their own (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 11, 11, 9];

const LEFT_BUTTON: i32 = 0x200;
const RIGHT_BUTTON: i32 = 0x202;
const LEFT_RELEASE: i32 = 0x206;
const UP: i32 = 0x209;
const DOWN: i32 = 0x20a;
const LEFT: i32 = 0x20b;
const RIGHT: i32 = 0x20c;
const SELECT: i32 = 0x20d;
const SELECT2: i32 = 0x20e;

/// Balls by column and row, counted from 1 as in moves.
type Balls = Vec<(i32, i32)>;

fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> String {
    let new = BlackBox::new_desc(p, &mut RandomState::new(seed), interactive);
    assert_eq!(new.aux, None, "Black Box has no aux data");
    new.desc
}

/// The description of a box with these balls.
fn desc_of(p: &Params, balls: &[(i32, i32)]) -> String {
    let mut bytes = vec![p.w as u8, p.h as u8];
    bytes.extend(
        balls
            .iter()
            .flat_map(|&(x, y)| [(x - 1) as u8, (y - 1) as u8]),
    );
    let bits = 8 * bytes.len();
    obfuscate_bitmap(&mut bytes, bits);
    bytes_to_hex(&bytes)
}

fn params(id: &str) -> Params {
    let mut p = BlackBox::default_params();
    BlackBox::decode_params(&mut p, id);
    p
}

fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<BlackBox>, TestCaseError> {
    Pair::with_c_colours(CGame::blackbox(), p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = BlackBox::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), BlackBox::encode_params(p, true)))
        .collect();
    assert_eq!(rust, CGame::blackbox().presets());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            // Digit runs that fit an int: beyond it C's `atoi` differs between
            // systems (Windows saturates, Linux and macOS truncate).
            "([whmMx +-]{1,2}[0-9]{0,9}){0,6}([a-z,:#][a-z,:#]{0,2})?",
            "w[0-9]{1,3}h[0-9]{1,3}m[0-9]{1,2}M[0-9]{1,2}",
            "w[1-4]h[1-4]m[0-9]M[0-9]",
        ],
        full: bool,
    ) {
        let c = CGame::blackbox();
        let p = params(&s);
        prop_assert_eq!(BlackBox::encode_params(&p, full), c.encode_params(&s, full));
        let rust = BlackBox::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Valid parameters up to `max` squares a side, whose maximum fits the
/// arena: C looks for free squares forever if it draws too many balls.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (2..=max, 2..=max)
        .prop_flat_map(|(w, h)| (Just((w, h)), 1..w * h))
        .prop_flat_map(|((w, h), min)| (Just((w, h, min)), min..=w * h))
        .prop_map(|((w, h, min_balls), max_balls)| Params {
            w,
            h,
            min_balls,
            max_balls,
        })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, p) in BlackBox::presets().presets() {
        let encoded = BlackBox::encode_params(p, true);
        for seed in 0..500 {
            let seed = format!("{seed}");
            let (c_desc, _) = CGame::blackbox().new_desc(&encoded, seed.as_bytes(), true);
            assert_eq!(
                rust_desc(p, seed.as_bytes(), true),
                c_desc,
                "{encoded}#{seed}"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in prop_oneof![4 => any_params(12), 1 => any_params(60)],
        seed in seed(),
        interactive: bool,
    ) {
        let encoded = BlackBox::encode_params(&p, true);
        let (c_desc, _) = CGame::blackbox().new_desc(&encoded, &seed, interactive);
        prop_assert_eq!(rust_desc(&p, &seed, interactive), c_desc);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, balls) in any_params(4).prop_flat_map(|p| {
            // One more column and row than there are, and any count.
            let ball = (1..=p.w + 1, 1..=p.h + 1);
            (Just(p), prop::collection::vec(ball, 0..=p.max_balls as usize + 1))
        }),
        size in prop_oneof![4 => Just(None), 1 => (0..6_i32, 0..6_i32).prop_map(Some)],
        cut in any::<prop::sample::Index>(),
        edit in 0..12_u8,
        ch in prop::sample::select(vec!['0', '1', '9', 'a', 'f', 'F', 'g', ' ', '-', 'é']),
    ) {
        let (w, h) = size.unwrap_or((p.w, p.h));
        let mut desc = desc_of(&Params { w, h, ..p }, &balls);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            3 => desc = desc.to_uppercase(),
            _ => {}
        }
        let rust = BlackBox::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let encoded = BlackBox::encode_params(&p, true);
        prop_assert_eq!(rust, CGame::blackbox().validate_desc(&encoded, &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Checking

/// Every set of marks against every layout of a 3 × 2 box, with no laser
/// fired and with one: the check, and giving up instead.
#[test]
fn every_check_of_a_small_box_matches() {
    let p = params("w3h2m1M5");
    let squares = |layout: u32| -> Balls {
        (0..6)
            .filter(|i| layout >> i & 1 == 1)
            .map(|i| (i % 3 + 1, i / 3 + 1))
            .collect()
    };
    std::thread::scope(|scope| {
        for part in 0..4 {
            let p = &p;
            scope.spawn(move || {
                // Not the empty box or the full one, which has 6 balls.
                for layout in (1..63).filter(|l| l % 4 == part) {
                    let desc = desc_of(p, &squares(layout));
                    for marks in 0..64 {
                        let marked = squares(marks);
                        let mut script: Vec<_> = marked
                            .iter()
                            .map(|(x, y)| Step::Execute(format!("T{x},{y}")))
                            .collect();
                        let laser = (layout + marks) % 15;
                        script.push(Step::Execute(format!("F{laser}")));
                        script.push(Step::Execute("R".to_owned()));
                        // Again without what the first check showed.
                        script.push(Step::Execute("LB1,1".to_owned()));
                        script.push(Step::Execute("R".to_owned()));
                        script.extend([Step::Solve, Step::Solve]);
                        pair(p, &desc, 32)
                            .and_then(|mut pair| pair.run(&script))
                            .unwrap_or_else(|e| panic!("balls {layout:b}, marks {marks:b}: {e}"));
                    }
                }
            });
        }
    });
}

// ---------------------------------------------------------------------
// Play

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x2000, 0x4000]);
    let arrows = (UP..=RIGHT, mods.clone()).prop_map(|(b, m)| b | m);
    let select = (SELECT..=SELECT2, mods.clone()).prop_map(|(b, m)| b | m);
    let press = (Just(RIGHT_BUTTON), mods).prop_map(|(b, m)| b | m);
    prop_oneof![
        8 => arrows,
        6 => select,
        3 => press,
        1 => 0x200..=0x208,
        1 => prop::sample::select(b"1aR ".to_vec()).prop_map(i32::from),
    ]
}

fn steps(p: Params, balls: &Balls, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let point = (-ts..ts * (p.w + 4), -ts..ts * (p.h + 4));
    let input = |(x, y): (i32, i32), button| Step::Input { x, y, button };
    // At `ts` pixels, square (x, y) starts at (ts/2 + ts x, ts/2 + ts y).
    let button_square = (ts / 2, ts / 2);
    let clicks = (point.clone(), any::<bool>()).prop_map(move |(at, released)| {
        let mut click = vec![input(at, LEFT_BUTTON)];
        click.extend(released.then(|| input(at, LEFT_RELEASE)));
        click
    });
    let other = (point, button()).prop_map(move |(at, b)| vec![input(at, b)]);
    let check = Just(vec![input(button_square, LEFT_BUTTON)]);
    let raw = prop_oneof![
        3 => "T[0-9]{1,2},[0-9]{1,2}|F[0-9]{1,2}|LB[0-9],[0-9]|L[CR][0-9]|R",
        1 => "[TFLRSBC0-9, +-]{0,7}",
    ]
    .prop_map(|text| vec![Step::Execute(text)]);
    // Toggles some of the balls' squares, then checks.
    let mark = prop::sample::subsequence(balls.clone(), balls.len() / 2..=balls.len()).prop_map(
        move |some| {
            let toggle = |(x, y)| Step::Execute(format!("T{x},{y}"));
            let check = [input(button_square, LEFT_BUTTON)];
            some.into_iter().map(toggle).chain(check).collect()
        },
    );
    let solve = Just(vec![Step::Solve]);
    let step = prop_oneof![20 => clicks, 20 => other, 4 => raw, 3 => check, 2 => mark, 1 => solve];
    prop::collection::vec(step, 0..50)
}

/// Any balls, some of them in one place, in a box with room for one number
/// of balls or a range.
fn game() -> impl Strategy<Value = (Params, String, i32, Vec<Vec<Step>>)> {
    // Few balls, so that some games are won.
    let few = (2..=8_i32, 2..=8_i32, 1..=3_i32, 0..=3_i32).prop_map(|(w, h, min, more)| Params {
        w,
        h,
        min_balls: min,
        max_balls: min + more,
    });
    (prop_oneof![1 => any_params(7), 3 => few], 1..=80_i32)
        .prop_flat_map(|(p, tilesize)| {
            let count = p.min_balls as usize..=p.max_balls as usize;
            let balls = prop::collection::vec((1..=p.w, 1..=p.h), count);
            (Just((p, tilesize)), balls)
        })
        .prop_flat_map(|((p, tilesize), balls)| {
            let desc = desc_of(&p, &balls);
            (
                Just(p),
                Just(desc),
                Just(tilesize),
                steps(p, &balls, tilesize),
            )
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn play_matches((p, desc, tilesize, script) in game()) {
        pair(&p, &desc, tilesize)?.run(&script.concat())?;
    }
}

/// Winning by mouse and by keyboard, after a check that found a mistake.
#[test]
fn winning_matches_c() {
    let p = params("w3h3m2M2");
    let desc = desc_of(&p, &[(1, 1), (3, 2)]);
    let click = |x: i32, y: i32| {
        [LEFT_BUTTON, LEFT_RELEASE].map(|button| Step::Input {
            // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
            x: 32 + 32 * x,
            y: 32 + 32 * y,
            button,
        })
    };
    let by_mouse = [
        click(1, 0),
        click(1, 1),
        click(2, 2),
        click(0, 0),
        click(2, 2),
        click(3, 2),
        click(0, 0),
    ]
    .concat();
    let by_keyboard = [
        // The laser above the first column, and the ball under it.
        &[UP, SELECT, DOWN, SELECT][..],
        // A wrong mark in the middle, not made while it is locked.
        &[DOWN, RIGHT, SELECT2, SELECT, SELECT2, SELECT],
        &[UP, UP, LEFT, LEFT, SELECT],
        // The check took the cursor back to the first square.
        &[DOWN, RIGHT, SELECT, RIGHT, SELECT],
        &[UP, UP, LEFT, LEFT, LEFT, SELECT],
    ]
    .concat()
    .into_iter()
    .map(|button| Step::Input { x: 0, y: 0, button })
    .collect::<Vec<_>>();
    for script in [by_mouse, by_keyboard] {
        let mut pair = pair(&p, &desc, 32).expect("same start");
        pair.run(&script).expect("same play");
        assert_eq!(BlackBox::status(&pair.rust.cur), GameStatus::Won);
        assert_eq!(pair.rust.status.as_deref(), Some("CORRECT! (1 error)"));
        // And on from there, past the end.
        pair.run(&[click(2, 0), click(1, 0), click(2, 2), click(0, 0)].concat())
            .expect("same play");
        pair.run(&[Step::Solve]).expect("same play");
    }
}

// ---------------------------------------------------------------------
// The mid-end: the flash and the highlighted laser, over undo and redo

/// In place of a button: the Solve menu entry.
const SOLVE: i32 = -1;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec![
            "w5h5m3M3#a", "w2h2m1M1#b", "w2h2m1M1#c", "w3h2m1M3#d", "w4h3m2M4#e",
        ]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    8 => Just(LEFT_BUTTON),
                    3 => Just(LEFT_RELEASE),
                    2 => Just(RIGHT_BUTTON),
                    6 => UP..=RIGHT,
                    6 => Just(SELECT),
                    1 => Just(SELECT2),
                    5 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')]),
                    1 => Just(SOLVE),
                ],
                // The button's corner more often than the others.
                prop_oneof![5 => (0..7_i32, 0..7_i32), 1 => Just((0, 0))],
                prop::sample::select(vec![0.0_f32, 0.05, 0.1, 0.2, 0.3]),
            ),
            0..60,
        ),
    ) {
        let mut c = CMidend::new(CGame::blackbox(), b"frames", true);
        let mut r = Midend::<BlackBox>::new(b"frames", true, MidendOptions::default());
        prop_assert_eq!(c.game_id(id), Ok(()));
        prop_assert!(r.game_id(id).is_ok());
        c.new_game();
        r.new_game();
        prop_assert_eq!(r.size(400, 400, false, 1.0), c.size(400, 400, false, 1.0));
        let ts = r.size(400, 400, false, 1.0).0 / (r.params().w + 3);
        for (button, (x, y), dt) in script {
            if button == SOLVE {
                prop_assert_eq!(r.solve().map_err(|e| e.message().to_owned()), c.solve());
            } else {
                let (px, py) = (ts + x * ts, ts + y * ts);
                let b = Button::from_raw(button).expect("scripts use valid codes");
                r.process_key(px, py, b);
                c.process_key(px, py, button);
            }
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
        ["7", "4", "3"],
        ["4", "7", "2-6"],
        ["5", "5", "6-2"],
        ["5", "5", "25"],
        ["5", "5", "24"],
        ["1", "9", "3"],
        ["256", "9", "3"],
        ["-2", "0", "3"],
        ["5", "5", "0"],
        ["5", "5", "-3"],
        ["5", "5", "3--6"],
        ["5", "5", "3 - 6"],
        [" 5x", "+7", " 4- 6 balls"],
        ["5", "5", ""],
    ] {
        let mut c = CMidend::new(CGame::blackbox(), b"dialog", true);
        let mut r = Midend::<BlackBox>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        let mut items = config.items;
        for (item, new) in items.iter_mut().zip(values) {
            let ConfigValue::String(value) = &mut item.value else {
                panic!("only text fields");
            };
            let _ = writeln!(text, "{}|-|string|{value}", item.name);
            new.clone_into(value);
        }
        assert_eq!(Some(text), c.get_config(0));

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
