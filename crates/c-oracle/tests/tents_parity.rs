//! Differential tests: the Rust `tents` module against C's `tents.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes, give C's
//!   description and aux data; mutated descriptions validate alike.
//! * The solver, on generated puzzles with some numbers or trees changed and
//!   with tents and grass given, and on arbitrary ones: the same move or error.
//! * Play: random scripts of clicks and drags with a mouse or a stylus, the
//!   cursor keys with modifiers, letters, parts of the solution, raw moves and
//!   junk, on generated and on arbitrary puzzles, compared step by step by the
//!   shared driver (`common/mod.rs`). The port's own colours are turned back
//!   into C's, and the grid's lines are drawn again where C does so.
//! * Winning by clicks and by keys, with the completion flash.
//! * Draw traces up to 48 pixels a tile. Above, lines are wider than C's; the
//!   size, the cursor's place and what clicks do still match.
//! * The Custom dialog, and play, through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{CColours, Pair, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{DrawCall, RecordingDrawing};
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::tents::{Difficulty, Move, Params, State, Step as MoveStep, Tents};

fn encode(p: Params) -> String {
    Tents::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Tents::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Tents::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Tents>, TestCaseError> {
    let c_calls = move |calls: &mut Vec<DrawCall>| c_draws(p, tilesize, calls);
    Pair::with_c_calls(CGame::tents(), &p, desc, tilesize, C_COLOURS, c_calls)
}

/// C's colour for each of the port's: the numbers, the cursor and the outline
/// of warnings have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 1, 6, 1, 1, 1];
/// C's colour for the grid's lines.
const C_GRID: usize = 1;

/// Turns the port's calls into C's, up to 48 pixels a tile. C draws the grid's
/// lines again each time, and leaves a square's lines out of what it updates.
fn c_draws(p: Params, ts: i32, calls: &mut Vec<DrawCall>) {
    for i in 1..calls.len() {
        if matches!(calls[i - 1], DrawCall::Unclip)
            && let DrawCall::Update { x, y, w, h } = &mut calls[i]
        {
            *x += 1;
            *y += 1;
            *w -= 1;
            *h -= 1;
        }
    }
    // The port draws no other lines.
    if calls.iter().any(|c| matches!(c, DrawCall::Line { .. })) {
        return;
    }
    let at = |x: i32| x * ts + ts / 2;
    let line = |(x1, y1), (x2, y2)| DrawCall::Line {
        x1,
        y1,
        x2,
        y2,
        colour: C_GRID,
    };
    let across = (0..=p.h).map(|y| line((at(0), at(y)), (at(p.w), at(y))));
    let down = (0..=p.w).map(|x| line((at(x), at(0)), (at(x), at(p.h))));
    calls.splice(0..0, across.chain(down));
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Tents::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::tents().presets());
    assert_eq!(rust.len(), 6);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9})?(d[etx]?)?[a-z ,:]{0,2}",
        full: bool,
    ) {
        let c = CGame::tents();
        let mut p = Tents::default_params();
        Tents::decode_params(&mut p, &s);
        prop_assert_eq!(Tents::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Tents::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in prop_oneof![-2..=5_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
        h in prop_oneof![-2..=5_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
    ) {
        let s = format!("{w}x{h}");
        let mut p = Tents::default_params();
        Tents::decode_params(&mut p, &s);
        let rust = Tents::validate_params(&p, true).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::tents().validate_params(&s, true), "{}", s);
    }
}

fn any_params(max: i32) -> impl Strategy<Value = Params> {
    let difficulty = prop::sample::select(vec![Difficulty::Easy, Difficulty::Tricky]);
    (4..=max, 4..=max, difficulty).prop_map(|(w, h, difficulty)| Params { w, h, difficulty })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Tents::presets().presets() {
        for seed in 0..40 {
            let seed = format!("{seed}");
            let c = CGame::tents().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(12), seed in seed()) {
        let c = CGame::tents().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// Any trees, sometimes with a tent or grass, and small numbers.
fn arbitrary_desc(p: Params) -> impl Strategy<Value = String> {
    let square = prop_oneof![
        30 => Just('.'),
        8 => Just('T'),
        1 => Just('!'),
        1 => Just('-'),
    ];
    let squares = prop::collection::vec(square, (p.w * p.h) as usize);
    let count = (p.w + p.h) as usize;
    let number = prop_oneof![20 => 0..4_i32, 1 => Just(12), 1 => Just(345), 1 => Just(6789)];
    let numbers = prop::collection::vec(number, count);
    (squares, numbers).prop_map(|(squares, numbers)| {
        let mut desc = String::new();
        let mut run = 0_u8;
        for square in squares.into_iter().chain(['T']) {
            if square == '.' {
                run += 1;
                if run > 25 {
                    desc.push('z');
                    run -= 25;
                }
                continue;
            }
            desc.push(if run == 0 {
                '_'
            } else {
                char::from(b'`' + run)
            });
            run = 0;
            if square != 'T' {
                desc.push(square);
            }
        }
        for number in numbers {
            let _ = write!(desc, ",{number}");
        }
        desc
    })
}

/// A generated puzzle, sometimes with another number somewhere.
fn altered_desc(p: Params) -> impl Strategy<Value = String> {
    let change = prop::option::of((any::<prop::sample::Index>(), 0..4_i32));
    (seed(), change).prop_map(move |(seed, change)| {
        let desc = rust_desc(p, &seed).0;
        let Some((at, number)) = change else {
            return desc;
        };
        let mut parts: Vec<_> = desc.split(',').map(str::to_owned).collect();
        let at = 1 + at.index(parts.len() - 1);
        parts[at] = number.to_string();
        parts.join(",")
    })
}

fn any_desc(p: Params) -> impl Strategy<Value = String> {
    prop_oneof![1 => arbitrary_desc(p), 2 => altered_desc(p)]
}

/// Text to put into a description.
///
/// Numbers too large for an `int` are left out on Windows: C's `atoi` clamps
/// them there, while the port truncates them, as C does on Linux and macOS.
fn inserted_text() -> impl Strategy<Value = &'static str> {
    let mut texts = vec![
        "a", "_", "y", "z", "!", "-", "z_", "!!", "!-", "A", "`", "{", " ", "1", ",", ",,", ",1",
        ",x", ",-1",
    ];
    if !cfg!(windows) {
        texts.extend([",99999999999", ",4294967295"]);
    }
    prop::sample::select(texts)
}

/// Whether C can start a game: an assertion fails if 25 empty squares reach the
/// end of the grid.
fn c_can_start(p: Params, desc: &str) -> bool {
    let mut next = 0;
    desc.bytes().take_while(|&c| c != b',').all(|c| {
        next += match c {
            b'_' => 1,
            b'z' => 25,
            b'a'..=b'y' => i32::from(c - b'a') + 2,
            _ => 0,
        };
        c != b'z' || next < p.w * p.h
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in prop_oneof![any_params(5), any_params(12)]
            .prop_flat_map(|p| (Just(p), any_desc(p))),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in inserted_text(),
    ) {
        let mut desc = desc;
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 | 2 => desc.insert_str(at, text),
            3 if at < desc.len() => desc.replace_range(at..=at, text),
            _ => {}
        }
        let rust = Tents::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::tents().validate_desc(&encode(p), &desc), "{}", desc);
        if valid && c_can_start(p, &desc) {
            pair(p, &desc, 32)?;
        }
    }
}

/// `z` for the last squares passes validation, but fails C's assertions.
#[test]
fn trailing_blanks_start_a_game() {
    for (w, h, trees) in [(5, 5, "z_"), (4, 6, "z")] {
        let difficulty = Difficulty::Easy;
        let p = Params { w, h, difficulty };
        let desc = format!("{trees}{}", ",0".repeat((w + h) as usize));
        assert!(!c_can_start(p, &desc));
        assert_eq!(Tents::validate_desc(&p, &desc), Ok(()));
        assert_eq!(CGame::tents().validate_desc(&encode(p), &desc), Ok(()));
        let text = Tents::text_format(&start(p, &desc)).expect("always");
        assert!(!text.contains('T'), "{text}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(9).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = start(p, &desc);
        let rust = Tents::solve(&state, &state, None)
            .map(|mv| encode_move::<Tents>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::tents(), &encode(p), &desc, 32).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

#[test]
fn aux_is_used_like_in_c() {
    let p = Tents::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let aux = aux.expect("generated with aux data");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::tents(), &encode(p), &desc, 32);
    let solve = |aux| {
        Tents::solve(&state, &state, Some(aux))
            .map(|mv| encode_move::<Tents>(&mv))
            .map_err(|e| e.message().to_owned())
    };
    assert_eq!(solve(&aux), c.solve(Some(&aux)));
    // C would return it as the move.
    assert_eq!(solve("Sx"), c.solve(None));
}

// ---------------------------------------------------------------------
// Play

/// The tents that the solver finds, or none.
fn tents(p: Params, desc: &str) -> Vec<(i32, i32)> {
    let state = start(p, desc);
    let Ok(Move(steps)) = Tents::solve(&state, &state, None) else {
        return Vec::new();
    };
    let tents = steps.into_iter().filter_map(|step| match step {
        MoveStep::Tent(x, y) => Some((x, y)),
        _ => None,
    });
    tents.collect()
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
/// From a button's press to its drag and its release.
const DRAG: i32 = 3;
const RELEASE: i32 = 6;
const STYLUS: i32 = 0x0800;
const CTRL: i32 = 0x1000;
const SHIFT: i32 = 0x2000;

fn click(ts: i32, square: (i32, i32), button: i32) -> Vec<Step> {
    let at = middle(ts, square);
    vec![input(at, button), input(at, button + RELEASE)]
}

fn mouse() -> impl Strategy<Value = i32> {
    prop::sample::select(vec![LEFT, RIGHT, RIGHT, LEFT | STYLUS, RIGHT | STYLUS])
}

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, CTRL, SHIFT, CTRL | SHIFT, 0x4000]);
    let letters: Vec<i32> = "TNBTNBtnbX1".bytes().map(i32::from).collect();
    let base = prop_oneof![
        12 => 0x209..=0x20c,
        8 => prop::sample::select(vec![0x20d, 0x20e]),
        5 => prop::sample::select(letters),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x0d]),
        // Any part of a drag, also with the middle button.
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let tents = tents(p, desc);
    let (w, h) = (p.w, p.h);
    let square = move || (0..w, 0..h);
    let anywhere = move || (-ts..ts * (w + 2) + 2, -ts..ts * (h + 2) + 2);

    let clicks = (square(), mouse()).prop_map(move |(at, button)| click(ts, at, button));
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let drag = (
        square(),
        prop::collection::vec(anywhere(), 0..4),
        mouse(),
        any::<bool>(),
    )
        .prop_map(move |(from, path, button, is_released)| {
            let mut steps = vec![input(middle(ts, from), button)];
            steps.extend(path.iter().map(|&at| input(at, button + DRAG)));
            if is_released {
                let at = path.last().copied().unwrap_or(middle(ts, from));
                steps.push(input(at, button + RELEASE));
            }
            steps
        });
    let part = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if tents.is_empty() {
            return Vec::new();
        }
        let first = first.index(tents.len());
        let some = &tents[first..tents.len().min(first + count)];
        some.iter().flat_map(|&at| click(ts, at, LEFT)).collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let raw = (
        prop::sample::select(vec!['T', 'T', 'N', 'B']),
        -1..=w,
        -1..=h,
    )
        .prop_map(move |(kind, x, y)| one(format!("{kind}{x},{y}")));
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;;",
        ";S",
        "SS",
        "S;S",
        "T",
        "T0",
        "T0,",
        "T0,0;",
        "T0,0;;",
        "T 0, 0",
        "T+0,0",
        "T0 ,0",
        "T0,0x",
        "T0,0;N0,0",
        "T0,0;T1,0;T2,0;T3,0;T0,1;T1,1;T2,1",
        "T0,0;S",
        "S;T0,0",
        "T99999999999,0",
        "T4294967296,0",
        "t0,0",
        "X0,0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        16 => clicks,
        16 => press,
        8 => drag,
        1 => Just(vec![Step::Solve]),
        4 => part,
        8 => raw,
        3 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(5), 3 => any_params(9)],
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
    for (_, &p) in Tents::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let tents = tents(p, &desc);
            let mut clicked = pair(p, &desc, ts).expect("same start");
            for &tent in &tents {
                clicked.run(&click(ts, tent, LEFT)).expect("same play");
            }
            assert_eq!(Tents::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");
            // It stays won.
            clicked.run(&click(ts, tents[0], LEFT)).expect("same play");
            assert_eq!(Tents::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");

            let mut typed = pair(p, &desc, ts).expect("same start");
            typed
                .run(&[input((0, 0), 0x20d)])
                .expect("shows the cursor");
            let mut cursor = (0, 0);
            for &to in &tents {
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
            assert_eq!(Tents::status(&typed.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

/// Above 48 pixels a tile lines are wider than C's, but the size of the
/// picture, where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params {
        w: 5,
        h: 4,
        difficulty: Difficulty::Easy,
    };
    let (desc, _) = rust_desc(p, b"large");
    let state = start(p, &desc);
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::tents(), &encode(p), &desc, ts);
        let mut ui = Tents::new_ui(None);
        assert_eq!(Tents::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Tents::new_drawstate(&state);
        Tents::set_size(&mut ds, &p, ts);
        let step = ts as usize / 7;
        for y in (0..ts * (p.h + 2)).step_by(step) {
            for x in (0..ts * (p.w + 2)).step_by(step) {
                // Drags from here to the middle, back, and an arrow key.
                let centre = (ts * 3, ts * 2 + ts / 3);
                for ((x, y), raw) in [
                    ((x, y), LEFT),
                    ((x, y), LEFT + RELEASE),
                    ((x, y), RIGHT),
                    (centre, RIGHT + RELEASE),
                    (centre, RIGHT),
                    ((x, y), RIGHT + RELEASE),
                    ((0, 0), 0x209 + (x + y) % 4),
                ] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Tents::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Tents>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Tents::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            ((-2..322_i32, -2..322_i32), prop_oneof![key(), mouse()]),
            0..60,
        ),
        stylus: bool,
    ) {
        let mut c = CMidend::new(CGame::tents(), &seed, true);
        let mut r = Midend::<Tents>::new(&seed, true, MidendOptions::default());
        let p = Tents::default_params();
        c.new_game();
        r.new_game();
        c.size(320, 320, false, 1.0);
        r.size(320, 320, false, 1.0);
        for ((x, y), button) in steps {
            let button = if stylus { button } else { button & !STYLUS };
            r.process_key(x, y, Button::from_raw(button).expect("a button"));
            c.process_key(x, y, button);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            c_draws(p, 32, &mut frame.calls);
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
        ["8", "8", "0"],
        ["10", "6", "1"],
        ["4", "4", "1"],
        ["3", "8", "0"],
        ["8", "3", "0"],
        ["99999", "99999", "1"],
        [" 5x", "7", "1"],
        ["", "-1", "0"],
    ] {
        let mut c = CMidend::new(CGame::tents(), b"dialog", true);
        let mut r = Midend::<Tents>::new(b"dialog", true, MidendOptions::default());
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
