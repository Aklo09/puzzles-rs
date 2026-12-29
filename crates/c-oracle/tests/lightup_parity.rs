//! Differential tests: the Rust `lightup` module against C's `lightup.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random parameters, give C's
//!   description; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with a number changed, and on
//!   arbitrary ones, also from a position in the middle of a game: the same
//!   move or error.
//! * Play: random scripts of clicks with a mouse or a stylus, the cursor keys
//!   with modifiers, letters, parts of the solution, raw moves and junk, on
//!   generated and on arbitrary puzzles, compared step by step by the shared
//!   driver (`common/mod.rs`). The port's own colours are turned back into C's.
//!   Keys that show the cursor redraw at once, which C forgets.
//! * Winning by clicks and by keys, with the completion flash.
//! * Draw traces up to 48 pixels a tile. Above, lines are wider than C's; the
//!   size, the cursor's place and what clicks do still match.
//! * The Custom dialog, the preference, and play, through both mid-ends.

use std::fmt::Write as _;

use crate::common::{CColours, Pair, Step, encode as encode_move};
use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::lightup::{
    Difficulty, LightUp, Move, Params, State, Step as MoveStep, Symmetry,
};

fn encode(p: Params) -> String {
    LightUp::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = LightUp::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    LightUp::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<LightUp>, TestCaseError> {
    let mut pair = Pair::with_c_colours(CGame::lightup(), &p, desc, tilesize, C_COLOURS)?;
    pair.shows_cursor = true;
    Ok(pair)
}

/// C's colour for each of the port's: the cursor on lit and black squares, the
/// numbers, the outline of lights, the marks and the flash have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 6, 6, 3, 5, 2, 2, 2, 1];

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = LightUp::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::lightup().presets());
    assert_eq!(rust.len(), 9);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9})?(b[0-9]{0,3})?(s[0-9]{0,2})?r?(d[0-9]{0,2})?[a-z ,:-]{0,2}",
        full: bool,
    ) {
        let c = CGame::lightup();
        let mut p = LightUp::default_params();
        LightUp::decode_params(&mut p, &s);
        prop_assert_eq!(LightUp::encode_params(&p, full), c.encode_params(&s, full));
        let rust = LightUp::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn odd_params_validate_alike(
        w in prop_oneof![-2..=5_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
        h in prop_oneof![-2..=5_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
        percent in prop_oneof![Just(4), Just(5), Just(100), Just(101), Just(-1)],
        symmetry in -1..=5_i32,
        difficulty in -1..=3_i32,
    ) {
        for s in [
            format!("{w}x{h}"),
            format!("{w}x{h}b{percent}"),
            format!("{w}x{h}s{symmetry}"),
            format!("{w}x{h}s{symmetry}d{difficulty}"),
            format!("{w}x{h}b{percent}s{symmetry}d{difficulty}"),
        ] {
            let mut p = LightUp::default_params();
            LightUp::decode_params(&mut p, &s);
            let rust = LightUp::validate_params(&p, true).map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, CGame::lightup().validate_params(&s, true), "{}", s);
        }
    }
}

const SYMMETRIES: [Symmetry; 5] = [
    Symmetry::None,
    Symmetry::Mirror2,
    Symmetry::Rotate2,
    Symmetry::Mirror4,
    Symmetry::Rotate4,
];

/// Sizes from 2 × 2, and all kinds of puzzles. Tricky and Hard ones only have
/// 7 × 7 squares or more, a usual part of them black: in small or dense grids
/// there may be none, and both generators would look for ever.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    let symmetry = || prop::sample::select(SYMMETRIES.to_vec());
    let easy = (
        2..=max,
        2..=max,
        5..=60_i32,
        symmetry(),
        Just(Difficulty::Easy),
    );
    let hard = prop::sample::select(vec![Difficulty::Tricky, Difficulty::Hard]);
    let hard = (
        7..=max.max(7),
        7..=max.max(7),
        15..=25_i32,
        symmetry(),
        hard,
    );
    let harder = u32::from(max >= 7);
    prop_oneof![2 => easy, harder => hard]
        .prop_map(|(w, h, black_percent, symmetry, difficulty)| Params {
            w,
            h: if symmetry == Symmetry::Rotate4 { w } else { h },
            black_percent,
            symmetry,
            difficulty,
        })
        .prop_filter("valid", |p| LightUp::validate_params(p, true).is_ok())
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

/// A seed for which [`any_params`] give a puzzle.
///
/// About one Hard puzzle in 18,000 never ends, in C too. So those that aren't
/// Easy only have eight seeds: all their puzzles up to 9 × 9 were tried, and end.
fn seed_for(p: Params) -> BoxedStrategy<Vec<u8>> {
    if p.difficulty == Difficulty::Easy {
        seed().boxed()
    } else {
        (b'0'..=b'7').prop_map(|digit| vec![digit]).boxed()
    }
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in LightUp::presets().presets() {
        for seed in 0..if p.w > 10 { 10 } else { 40 } {
            let seed = format!("{seed}");
            let c = CGame::lightup().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn random_params_generate_c_descriptions(
        (p, seed) in any_params(9).prop_flat_map(|p| (Just(p), seed_for(p))),
    ) {
        let c = CGame::lightup().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// Up to 100% black squares, for which every number goes.
#[test]
fn black_grids_generate_c_descriptions() {
    for symmetry in SYMMETRIES {
        for black_percent in [70, 85, 95, 100] {
            let p = Params {
                w: 5,
                h: 5,
                black_percent,
                symmetry,
                difficulty: Difficulty::Easy,
            };
            let c = CGame::lightup().new_desc(&encode(p), b"black", true);
            assert_eq!(rust_desc(p, b"black"), c, "{}", encode(p));
        }
    }
}

/// Any black squares and numbers.
fn arbitrary_desc(p: Params) -> impl Strategy<Value = String> {
    let square = prop_oneof![
        30 => Just('.'),
        5 => Just('B'),
        5 => prop::sample::select(vec!['0', '1', '1', '2', '3', '4']),
    ];
    prop::collection::vec(square, (p.w * p.h) as usize).prop_map(|squares| {
        let mut desc = String::new();
        let mut run = 0_u8;
        for square in squares.into_iter().chain(['\0']) {
            if square == '.' && run < 26 {
                run += 1;
                continue;
            }
            if run > 0 {
                desc.push(char::from(b'`' + run));
            }
            run = u8::from(square == '.');
            if !matches!(square, '.' | '\0') {
                desc.push(square);
            }
        }
        desc
    })
}

/// A generated puzzle, sometimes with another number somewhere.
fn altered_desc(p: Params) -> impl Strategy<Value = String> {
    let change = prop::option::of((any::<prop::sample::Index>(), 0..=5_u8));
    (seed_for(p), change).prop_map(move |(seed, change)| {
        let mut desc = rust_desc(p, &seed).0.into_bytes();
        let black: Vec<usize> = (0..desc.len())
            .filter(|&i| !desc[i].is_ascii_lowercase())
            .collect();
        if let Some((at, number)) = change
            && !black.is_empty()
        {
            desc[black[at.index(black.len())]] = if number == 5 { b'B' } else { b'0' + number };
        }
        String::from_utf8(desc).expect("ASCII")
    })
}

fn any_desc(p: Params) -> impl Strategy<Value = String> {
    prop_oneof![1 => arbitrary_desc(p), 2 => altered_desc(p)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_params(8).prop_flat_map(|p| (Just(p), any_desc(p))),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "a", "b", "z", "B", "0", "4", "5", "S", "A", "`", "{", " ", "/", ",", "zz",
        ]),
    ) {
        let mut desc = desc;
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 | 2 => desc.insert_str(at, text),
            3 if at < desc.len() => desc.replace_range(at..=at, text),
            _ => {}
        }
        let rust = LightUp::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::lightup().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    /// From the start, and with lights and marks anywhere.
    #[test]
    fn solver_matches(
        (p, desc) in any_params(8).prop_flat_map(|p| (Just(p), any_desc(p))),
        marks in prop::collection::vec((any::<bool>(), 0..8_i32, 0..8_i32), 0..4),
    ) {
        let original = start(p, &desc);
        let mut current = original.clone();
        let mut c = CSession::new(CGame::lightup(), &encode(p), &desc, 32);
        for (is_light, x, y) in marks {
            let step = if is_light { MoveStep::Light } else { MoveStep::NonLight };
            let mv = Move(vec![step(x % p.w, y % p.h)]);
            let next = LightUp::execute_move(&mut GameCtx::new(), &current, &mv);
            prop_assert_eq!(next.is_some(), c.execute(&encode_move::<LightUp>(&mv)));
            current = next.unwrap_or(current);
        }
        let rust = LightUp::solve(&original, &current, None)
            .map(|mv| encode_move::<LightUp>(&mv))
            .map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.solve(None), "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// The lights that the solver finds, or none.
fn lights(p: Params, desc: &str) -> Vec<(i32, i32)> {
    let state = start(p, desc);
    let Ok(Move(steps)) = LightUp::solve(&state, &state, None) else {
        return Vec::new();
    };
    let lights = steps.into_iter().filter_map(|step| match step {
        MoveStep::Light(x, y) => Some((x, y)),
        _ => None,
    });
    lights.collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The middle of a square.
fn middle(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    (ts / 2 + x * ts + ts / 2, ts / 2 + y * ts + ts / 2)
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;
const STYLUS: i32 = 0x0800;

fn mouse() -> impl Strategy<Value = i32> {
    prop::sample::select(vec![LEFT, LEFT, RIGHT, LEFT | STYLUS, RIGHT | STYLUS])
}

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x2000, 0x3000, 0x4000, STYLUS]);
    let letters: Vec<i32> = "iIiIlLsS1".bytes().map(i32::from).collect();
    let base = prop_oneof![
        12 => 0x209..=0x20c,
        8 => prop::sample::select(vec![0x20d, 0x20e]),
        4 => prop::sample::select(letters),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x0d]),
        // Any button, pressed, dragged or let go.
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let lights = lights(p, desc);
    let (w, h) = (p.w, p.h);
    let square = move || (0..w, 0..h);
    let anywhere = move || (-ts..ts * (w + 2) + 2, -ts..ts * (h + 2) + 2);

    let clicks = (square(), mouse()).prop_map(move |(at, b)| vec![input(middle(ts, at), b)]);
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let part = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if lights.is_empty() {
            return Vec::new();
        }
        let first = first.index(lights.len());
        let some = &lights[first..lights.len().min(first + count)];
        some.iter().map(|&at| input(middle(ts, at), LEFT)).collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let raw = (prop::sample::select(vec!['L', 'L', 'I']), -1..=w, -1..=h)
        .prop_map(move |(kind, x, y)| one(format!("{kind}{x},{y}")));
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;;",
        ";S",
        "SS",
        "S;S",
        "L",
        "L0",
        "L0,",
        "L0,0;",
        "L0,0;;",
        "L 0, 0",
        "L+0,0",
        "L0 ,0",
        "L0,0x",
        "L0,0;I0,0",
        "I0,0;L0,0;I0,1;L1,0;L1,1",
        "L0,0;L0,0",
        "L0,0;S",
        "S;L0,0",
        "L99999999999,0",
        "L4294967296,0",
        "l0,0",
        "X0,0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        20 => clicks,
        20 => press,
        1 => Just(vec![Step::Solve]),
        4 => part,
        6 => raw,
        3 => odd,
    ];
    prop::collection::vec(step, 0..50)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(4), 3 => any_params(8)],
            prop_oneof![1 => 1..=48_i32, 1 => Just(32)],
        )
            .prop_flat_map(|(p, ts)| (Just(p), any_desc(p), Just(ts)))
            .prop_flat_map(|(p, desc, ts)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), steps)
            }),
    ) {
        pair(p, &desc, tilesize)?.run(&steps.concat())?;
    }
}

/// Clicks, and keys from the top left corner: both end with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 32;
    for (_, &p) in LightUp::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let lights = lights(p, &desc);
            let mut clicked = pair(p, &desc, ts).expect("same start");
            for &light in &lights {
                let click = input(middle(ts, light), LEFT);
                clicked.run(&[click]).expect("same play");
            }
            assert_eq!(LightUp::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");
            // It stays won.
            let click = input(middle(ts, lights[0]), LEFT);
            clicked.run(&[click]).expect("same play");
            assert_eq!(LightUp::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");

            let mut typed = pair(p, &desc, ts).expect("same start");
            typed
                .run(&[input((0, 0), 0x20d)])
                .expect("shows the cursor");
            let mut cursor = (0, 0);
            for &to in &lights {
                let mut keys = Vec::new();
                for (from, to, back, forth) in [
                    (cursor.0, to.0, 0x20b, 0x20c),
                    (cursor.1, to.1, 0x209, 0x20a),
                ] {
                    let key = if to < from { back } else { forth };
                    keys.extend(vec![input((0, 0), key); from.abs_diff(to) as usize]);
                }
                keys.push(input((0, 0), 0x20d));
                typed.run(&keys).expect("same keys");
                cursor = to;
            }
            assert_eq!(LightUp::status(&typed.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

/// Above 48 pixels a tile lines are wider than C's, but the size of the
/// picture, where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let mut p = LightUp::default_params();
    (p.w, p.h, p.symmetry) = (5, 4, Symmetry::Rotate2);
    let (desc, _) = rust_desc(p, b"large");
    let state = start(p, &desc);
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::lightup(), &encode(p), &desc, ts);
        let mut ui = LightUp::new_ui(None);
        assert_eq!(LightUp::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = LightUp::new_drawstate(&state);
        LightUp::set_size(&mut ds, &p, ts);
        let step = ts as usize / 7;
        for y in (0..ts * (p.h + 2)).step_by(step) {
            for x in (0..ts * (p.w + 2)).step_by(step) {
                for raw in [LEFT, 0x209 + (x + y) % 4, RIGHT, 0x20d, 0x20e] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match LightUp::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<LightUp>(&mv)),
                    };
                    let was_hidden = c.cursor().is_none();
                    let mut result = c.interpret(x, y, raw);
                    // The port redraws when a key shows the cursor.
                    if was_hidden && c.cursor().is_some() {
                        result = CMoveResult::UiUpdate;
                    }
                    assert_eq!(rust, result, "({x}, {y}) at {ts}");
                    let cursor = LightUp::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end

/// C's `CFG_PREFS`.
const PREFS: i32 = 3;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            ((-2..258_i32, -2..258_i32), prop_oneof![key(), mouse()]),
            0..60,
        ),
        shows_marks: bool,
    ) {
        let mut c = CMidend::new(CGame::lightup(), &seed, true);
        let mut r = Midend::<LightUp>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(256, 256, false, 1.0);
        r.size(256, 256, false, 1.0);

        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        let mut values = Vec::new();
        for item in &mut config {
            if item.keyword == Some("show-lit-blobs") {
                item.value = ConfigValue::Bool(shows_marks);
            }
            let is_on = item.as_bool().expect("only yes or no");
            values.push(if is_on { "1" } else { "0" });
        }
        r.set_config(ConfigKind::Prefs, &config).expect("accepted");
        prop_assert_eq!(c.set_config(PREFS, &values), Ok(()));

        for ((x, y), button) in steps {
            r.process_key(x, y, Button::from_raw(button).expect("a button"));
            c.process_key(x, y, button);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            prop_assert_eq!(frame.to_string(), c.force_redraw());
            prop_assert_eq!(
                r.cursor_location().map(|r| (r.x, r.y, r.w, r.h)),
                c.cursor()
            );
        }
        let mut save = Vec::new();
        r.serialise(&mut save).expect("written to memory");
        prop_assert_eq!(
            String::from_utf8_lossy(&save).into_owned(),
            String::from_utf8_lossy(&c.serialise()).into_owned()
        );
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["7", "7", "20", "4", "0"],
        ["6", "9", "25", "2", "1"],
        ["6", "9", "25", "4", "1"],
        ["2", "2", "20", "3", "0"],
        ["2", "3", "20", "3", "0"],
        ["1", "8", "20", "0", "0"],
        ["8", "8", "4", "0", "0"],
        ["8", "8", "101", "0", "0"],
        ["99999", "99999", "20", "0", "0"],
        [" 5x", "7", "20%", "1", "0"],
        ["", "-1", "", "0", "0"],
    ] {
        let mut c = CMidend::new(CGame::lightup(), b"dialog", true);
        let mut r = Midend::<LightUp>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let value = match &item.value {
                ConfigValue::String(value) => format!("string|{value}"),
                ConfigValue::Bool(value) => format!("bool|{}", u8::from(*value)),
                ConfigValue::Choices {
                    names, selected, ..
                } => format!("choices|{selected}|{}", names.join(",")),
            };
            let _ = writeln!(text, "{}|-|{value}", item.name);
        }
        assert_eq!(Some(text), c.get_config(0));

        let mut items = config.items;
        for (item, v) in items.iter_mut().zip(values) {
            match &mut item.value {
                ConfigValue::String(value) => v.clone_into(value),
                ConfigValue::Bool(value) => *value = v == "1",
                ConfigValue::Choices { selected, .. } => *selected = v.parse().expect("a number"),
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
