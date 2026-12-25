//! Differential tests: the Rust `pegs` module against C's `pegs.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random boards of random
//!   sizes, give C's description.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * Play: random scripts of whole drags, clicks, arrow and select keys and
//!   raw move strings, on generated and on arbitrary valid descriptions,
//!   compared step by step by the shared driver (`common/mod.rs`).
//! * Winning by drags and by keyboard, with C's flash.
//! * Both mid-ends, with undo and redo, stopped anywhere in a drag or in
//!   the flash: the same frame and save file.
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
use puzzles_games::pegs::{Board, Params, Pegs};

/// C's index for each palette entry: the port gives the holes, which C
/// draws in `COL_LOWLIGHT` and with the cursor in `COL_HIGHLIGHT`, entries
/// of their own (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 2, 1];

const PRESS: i32 = 0x200;
const DRAG: i32 = 0x203;
const RELEASE: i32 = 0x206;
const UP: i32 = 0x209;
const RIGHT: i32 = 0x20c;
const SELECT: i32 = 0x20d;
const SELECT2: i32 = 0x20e;

fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> String {
    let new = Pegs::new_desc(p, &mut RandomState::new(seed), interactive);
    assert_eq!(new.aux, None, "Pegs has no aux data");
    new.desc
}

fn params(id: &str) -> Params {
    let mut p = Pegs::default_params();
    Pegs::decode_params(&mut p, id);
    p
}

fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<Pegs>, TestCaseError> {
    Pair::with_c_colours(CGame::pegs(), p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Pegs::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), Pegs::encode_params(p, true)))
        .collect();
    assert_eq!(rust, CGame::pegs().presets());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            "[0-9 +-]{0,11}(x[0-9 +-]{0,11})?(cross|octagon|random|[a-z0-9 ,]{0,8})",
            "[0-9]{1,2}(x[0-9]{1,2})?(cross|octagon|random)?",
            "[5-9]x[5-9](cross|octagon)",
        ],
        full: bool,
    ) {
        let c = CGame::pegs();
        let p = params(&s);
        prop_assert_eq!(Pegs::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Pegs::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Every cross and octagon, and random boards up to `max` squares a side.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    let fixed = prop::sample::select(vec![
        "5x7cross",
        "7x5cross",
        "7x7cross",
        "5x9cross",
        "9x5cross",
        "7x9cross",
        "9x7cross",
        "9x9cross",
        "7x7octagon",
    ])
    .prop_map(params);
    let random = (4..=max, 4..=max).prop_map(|(w, h)| Params {
        w,
        h,
        board: Board::Random,
    });
    prop_oneof![1 => fixed, 2 => random]
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, p) in Pegs::presets().presets() {
        let encoded = Pegs::encode_params(p, true);
        for seed in 0..100 {
            let seed = format!("{seed}");
            let (c_desc, _) = CGame::pegs().new_desc(&encoded, seed.as_bytes(), true);
            assert_eq!(
                rust_desc(p, seed.as_bytes(), true),
                c_desc,
                "{encoded}#{seed}"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(16),
        seed in seed(),
        interactive: bool,
    ) {
        let encoded = Pegs::encode_params(&p, true);
        let (c_desc, _) = CGame::pegs().new_desc(&encoded, &seed, interactive);
        prop_assert_eq!(rust_desc(&p, &seed, interactive), c_desc);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(6),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..6_u8,
        ch in prop::sample::select(vec!['P', 'H', 'O', 'p', ' ', '0', 'é']),
    ) {
        let mut desc = rust_desc(&p, &seed, false);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            3 => desc = desc.replace('P', "H"),
            4 => desc = desc.replace('H', "P"),
            _ => {}
        }
        let rust = Pegs::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let encoded = Pegs::encode_params(&p, true);
        prop_assert_eq!(rust, CGame::pegs().validate_desc(&encoded, &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// A piece of play, as steps. A press that lifts a peg must be released
/// before the next one, and the peg not chosen with the keyboard
/// meanwhile: C asserts on both. So a drag comes whole.
fn gesture(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let ts = tilesize;
    let input = |(x, y): (i32, i32), button| Step::Input { x, y, button };
    let anywhere = (-ts..ts * (p.w + 2), -ts..ts * (p.h + 2));
    let square = (0..p.w, 0..p.h);
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x2000, 0x4000]);

    // From a square to one two away, the way of most legal moves.
    let jump = (square.clone(), 0..4_usize, 0..ts, 0..ts).prop_map(move |((x, y), dir, ox, oy)| {
        let (dx, dy) = [(2, 0), (0, 2), (-2, 0), (0, -2)][dir];
        let at = |x, y| (ts / 2 + x * ts + ox, ts / 2 + y * ts + oy);
        let (from, to) = (at(x, y), at(x + dx, y + dy));
        vec![input(from, PRESS), input(to, DRAG), input(to, RELEASE)]
    });
    // Anywhere, with arrow keys and moves from elsewhere in between.
    let middle = prop_oneof![
        6 => anywhere.clone().prop_map(move |at| input(at, DRAG)),
        1 => (UP..=RIGHT).prop_map(move |b| input((0, 0), b)),
        1 => text(p),
    ];
    let drag = (
        anywhere.clone(),
        prop::collection::vec(middle, 0..4),
        anywhere.clone(),
    )
        .prop_map(move |(from, middle, to)| {
            let mut steps = vec![input(from, PRESS)];
            steps.extend(middle);
            steps.push(input(to, RELEASE));
            steps
        });
    let arrow = (UP..=RIGHT, mods.clone()).prop_map(move |(b, m)| vec![input((0, 0), b | m)]);
    let select = (SELECT..=SELECT2, mods).prop_map(move |(b, m)| vec![input((0, 0), b | m)]);
    // Show the cursor, choose the peg under it and jump.
    let choose = (UP..=RIGHT, UP..=RIGHT)
        .prop_map(move |(there, over)| [there, SELECT, over].map(|b| input((0, 0), b)).to_vec());
    let other = (
        anywhere,
        prop::sample::select(vec![0x201, 0x202, DRAG, RELEASE, 0x207, i32::from(b'1')]),
    )
        .prop_map(move |(at, b)| vec![input(at, b)]);
    prop_oneof![
        12 => jump,
        4 => drag,
        8 => arrow,
        4 => select,
        8 => choose,
        1 => other,
        2 => text(p).prop_map(|step| vec![step]),
    ]
}

/// A move string, as from a save file.
fn text(p: Params) -> impl Strategy<Value = Step> {
    let near = (0..p.w, 0..p.h, 0..4_usize).prop_map(|(x, y, dir)| {
        let (dx, dy) = [(2, 0), (0, 2), (-2, 0), (0, -2)][dir];
        format!("{x},{y}-{},{}", x + dx, y + dy)
    });
    prop_oneof![
        4 => near,
        1 => "[ +-]?[0-9],[ +-]?[0-9]-[ +-]?[0-9],[ +-]?[0-9][ ,x]?",
        1 => "[0-9]{1,11},[0-9]{1,11}-[0-9]{1,11},[0-9]{1,11}",
        1 => "[0-9, +x-]{0,9}",
    ]
    .prop_map(Step::Execute)
}

/// A generated description, or any valid one.
fn desc(p: Params) -> impl Strategy<Value = String> {
    let squares = prop::sample::select(vec!['P', 'P', 'P', 'H', 'H', 'O']);
    let arbitrary = prop::collection::vec(squares, (p.w * p.h) as usize)
        .prop_map(String::from_iter)
        .prop_filter("a valid description", move |desc| {
            Pegs::validate_desc(&p, desc).is_ok()
        });
    prop_oneof![1 => seed().prop_map(move |s| rust_desc(&p, &s, true)), 1 => arbitrary]
}

fn game() -> impl Strategy<Value = (Params, String, i32, Vec<Vec<Step>>)> {
    // Typed-in games can be smaller than generated ones.
    let small = (1..=5_i32, 1..=5_i32)
        .prop_filter("room for two pegs and a hole", |&(w, h)| w * h >= 3)
        .prop_map(|(w, h)| Params {
            w,
            h,
            board: Board::Random,
        });
    let generated = (any_params(8), 1..=80_i32).prop_flat_map(|(p, tilesize)| {
        let script = prop::collection::vec(gesture(p, tilesize), 0..40);
        (Just(p), desc(p), Just(tilesize), script)
    });
    let typed_in = (small, 1..=80_i32).prop_flat_map(|(p, tilesize)| {
        let squares = prop::sample::select(vec!['P', 'H', 'O']);
        let desc = prop::collection::vec(squares, (p.w * p.h) as usize)
            .prop_map(String::from_iter)
            .prop_filter("a valid description", move |desc| {
                Pegs::validate_desc(&p, desc).is_ok()
            });
        let script = prop::collection::vec(gesture(p, tilesize), 0..20);
        (Just(p), desc, Just(tilesize), script)
    });
    prop_oneof![2 => generated, 1 => typed_in]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn play_matches((p, desc, tilesize, script) in game()) {
        pair(&p, &desc, tilesize)?.run(&script.concat())?;
    }
}

/// The last jump of a game, by mouse and by keyboard.
#[test]
fn winning_matches_c() {
    let input = |x: i32, y: i32, button| Step::Input {
        // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
        x: 32 + 32 * x,
        y: 32 + 32 * y,
        button,
    };
    let by_mouse = vec![
        input(0, 0, PRESS),
        input(1, 0, DRAG),
        input(2, 0, RELEASE),
        input(2, 0, PRESS),
        input(2, 2, RELEASE),
    ];
    let by_keyboard = [SELECT, SELECT, RIGHT, SELECT2, UP + 1]
        .map(|b| input(0, 0, b))
        .to_vec();
    for script in [by_mouse, by_keyboard] {
        let mut pair = pair(&params("3x3random"), "PPHOOPOOH", 32).expect("same start");
        pair.run(&script).expect("same play");
        assert_eq!(Pegs::status(&pair.rust.cur), GameStatus::Won);
    }
}

// ---------------------------------------------------------------------
// The mid-end: drags cut short by undo, and the flash

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec![
            "7x7cross#a", "7x7octagon#b", "5x5random#c", "3x3:PPHOOPOOH", "5x2:PPHPHOPPHP",
        ]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    5 => Just(PRESS),
                    4 => Just(DRAG),
                    5 => Just(RELEASE),
                    6 => UP..=RIGHT,
                    3 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')]),
                    3 => Just(SELECT),
                ],
                (0..7_i32, 0..7_i32),
                prop::sample::select(vec![0.0_f32, 0.05, 0.1, 0.13, 0.2]),
            ),
            0..60,
        ),
    ) {
        let mut c = CMidend::new(CGame::pegs(), b"frames", true);
        let mut r = Midend::<Pegs>::new(b"frames", true, MidendOptions::default());
        prop_assert_eq!(c.game_id(id), Ok(()));
        prop_assert!(r.game_id(id).is_ok());
        c.new_game();
        r.new_game();
        prop_assert_eq!(r.size(400, 400, false, 1.0), c.size(400, 400, false, 1.0));
        // Near enough to the tile size to hit every square.
        let ts = r.size(400, 400, false, 1.0).0 / (r.params().w + 1);
        let mut held = false;
        for (button, (x, y), dt) in script {
            // Choosing the peg being dragged makes C assert.
            if button == SELECT && held {
                continue;
            }
            held = match button {
                PRESS => true,
                RELEASE => false,
                _ => held,
            };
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
        ["7", "9", "0"],
        ["7", "7", "1"],
        ["6", "5", "2"],
        ["6", "6", "0"],
        ["9", "9", "1"],
        ["3", "5", "2"],
        ["-2", "0", "2"],
        [" 5x", "+7", "0"],
    ] {
        let mut c = CMidend::new(CGame::pegs(), b"dialog", true);
        let mut r = Midend::<Pegs>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let value = match &item.value {
                ConfigValue::String(v) => format!("string|{v}"),
                ConfigValue::Choices {
                    names, selected, ..
                } => format!("choices|{selected}|{}", names.join(",")),
                ConfigValue::Bool(_) => unreachable!("Pegs has no tick boxes"),
            };
            let _ = writeln!(text, "{}|-|{value}", item.name);
        }
        assert_eq!(Some(text), c.get_config(0));

        let mut items = config.items;
        for (item, v) in items.iter_mut().zip(values) {
            match &mut item.value {
                ConfigValue::Choices { selected, .. } => *selected = v.parse().unwrap(),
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
