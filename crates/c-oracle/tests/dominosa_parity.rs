//! Differential tests: the Rust `dominosa` module against C's `dominosa.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes, give C's
//!   description and aux data; mutated descriptions validate alike.
//! * The solver, on generated puzzles and on the right numbers in any order,
//!   which mostly contradict each other: the same move.
//! * Play: random scripts of clicks with both buttons, the cursor keys, digits,
//!   parts of the solution, solutions, raw moves (which may lay dominoes over
//!   the end of a row) and junk, on generated and on arbitrary puzzles,
//!   compared step by step by the shared driver (`common/mod.rs`). The port's
//!   own colours and line widths are turned back into C's.
//! * Winning by clicks and by keys, with the completion flash.
//! * The Custom dialog, and play, through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CSession};
use common::{CColours, Pair, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{DrawCall, RecordingDrawing};
use puzzles_core::game::{Game, GameCtx, GameStatus};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::dominosa::{Difficulty, Dominosa, Move, Params, State, Step as MoveStep};

fn encode(p: Params) -> String {
    Dominosa::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Dominosa::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Dominosa::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Dominosa>, TestCaseError> {
    Pair::with_c_calls(
        CGame::dominosa(),
        &p,
        desc,
        tilesize,
        C_COLOURS,
        c_line_widths,
    )
}

/// C's colour for each of the port's: the highlights on dominoes and the
/// cursor have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 6, 7, 1, 4];
/// C's colour for the lines between squares.
const C_EDGE: usize = 5;

/// Makes the lines between squares one pixel wide, and the cursor's corners one
/// or two. The port's are wider than C's above 48 pixels a tile.
fn c_line_widths(calls: &mut Vec<DrawCall>) {
    // The square being drawn, and the lines of the cursor in it so far. The
    // game draws no other lines.
    let (mut left, mut top, mut ts) = (0, 0, 1);
    let mut drawn = 0;
    // All the cursor's lines in each square, to tell which ones C draws.
    let mut counts = Vec::new();
    for call in &*calls {
        match call {
            DrawCall::Clip { .. } => counts.push(0),
            DrawCall::Line { .. } => *counts.last_mut().expect("in a square") += 1,
            _ => {}
        }
    }
    let mut counts = counts.into_iter();
    let mut in_c = 0;
    calls.retain_mut(|call| {
        let width = (ts + 47) / 48;
        match call {
            DrawCall::Clip { x, y, w, .. } => {
                (left, top, ts) = (*x, *y, *w);
                drawn = 0;
                // Eight lines a pixel.
                in_c = counts.next().expect("counted") / ((ts + 47) / 48);
            }
            DrawCall::Line { .. } => {
                drawn += 1;
                return drawn <= in_c;
            }
            DrawCall::Rect { x, y, w, h, colour } if *colour == C_EDGE => {
                if *h == width {
                    *h = 1;
                    *y += if *y > top { width - 1 } else { 0 };
                } else if *w == width {
                    *w = 1;
                    *x += if *x > left { width - 1 } else { 0 };
                }
            }
            _ => {}
        }
        true
    });
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Dominosa::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::dominosa().presets());
    assert_eq!(rust.len(), 12);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs). C reads past the
    /// end of its list of letters when it encodes an unknown difficulty.
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}([a-z]?(d[tbheax]?)?){0,3}[a-z ,:]?",
        full: bool,
    ) {
        let c = CGame::dominosa();
        let mut p = Dominosa::default_params();
        Dominosa::decode_params(&mut p, &s);
        let full_encoding = full && p.difficulty.is_some();
        prop_assert_eq!(
            Dominosa::encode_params(&p, full_encoding),
            c.encode_params(&s, full_encoding)
        );
        let rust = Dominosa::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        n in prop_oneof![-2..=3_i32, 46_335..=46_345_i32, i32::MAX - 4..=i32::MAX],
    ) {
        let s = format!("{n}db");
        let mut p = Dominosa::default_params();
        Dominosa::decode_params(&mut p, &s);
        let rust = Dominosa::validate_params(&p, true).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::dominosa().validate_params(&s, true), "{}", s);
    }
}

/// Harder puzzles only up to a size that both generate quickly.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    use Difficulty::{Ambiguous, Basic, Extreme, Hard, Trivial};
    let difficulty = prop::sample::select(vec![Trivial, Basic, Hard, Extreme, Ambiguous]);
    (1..=max, difficulty).prop_map(|(n, difficulty)| {
        let difficulty = match difficulty {
            Hard | Extreme if n > 5 => Basic,
            Basic | Trivial if n > 7 => Ambiguous,
            difficulty => difficulty,
        };
        Params {
            n,
            difficulty: Some(difficulty),
        }
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

/// Eight threads share the seeds, as the harder presets take a while.
#[test]
fn presets_generate_c_descriptions() {
    let check = |first: usize| {
        for (_, &p) in Dominosa::presets().presets() {
            for seed in (first..24).step_by(8) {
                let seed = format!("{seed}");
                let c = CGame::dominosa().new_desc(&encode(p), seed.as_bytes(), true);
                let rust = rust_desc(p, seed.as_bytes());
                assert_eq!(rust, c, "{} seed {seed}", encode(p));
            }
        }
    };
    std::thread::scope(|scope| {
        for first in 0..8 {
            scope.spawn(move || check(first));
        }
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(12), seed in seed()) {
        let c = CGame::dominosa().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// Every number as often as it must be there, in any order.
fn arbitrary_desc(p: Params) -> impl Strategy<Value = String> {
    let numbers: Vec<i32> = (0..=p.n)
        .flat_map(|number| vec![number; p.n as usize + 2])
        .collect();
    Just(numbers).prop_shuffle().prop_map(|numbers| {
        let mut desc = String::new();
        for number in numbers {
            let _ = if number < 10 {
                write!(desc, "{number}")
            } else {
                write!(desc, "[{number}]")
            };
        }
        desc
    })
}

fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let generated = seed().prop_map(move |seed| rust_desc(p, &seed).0);
    prop_oneof![1 => arbitrary_desc(p), 1 => generated]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in prop_oneof![any_params(3), any_params(12)]
            .prop_flat_map(|p| (Just(p), arbitrary_desc(p))),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        text in prop::sample::select(vec![
            "0", "1", "2", "9", "[", "]", "[]", "[1]", "[0]", "[02]", "[+1]", "[ 1]", "[-1]",
            "[12]", "[13]", "[99999999999]", "a", " ", "-", "/", ":",
        ]),
    ) {
        let mut desc = desc;
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert_str(at, text),
            2 if at < desc.len() => desc.replace_range(at..=at, text),
            _ => {}
        }
        let rust = Dominosa::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::dominosa().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }
}

/// Whether C can solve a puzzle: an assertion fails if the last domino can't be
/// anywhere and it gets as far as the hardest rules.
fn c_can_solve(p: Params, desc: &str) -> bool {
    let numbers = numbers(desc);
    let w = p.n as usize + 2;
    (0..numbers.len()).any(|i| {
        let is_last = |i: usize| numbers.get(i) == Some(&p.n);
        is_last(i) && ((i % w + 1 < w && is_last(i + 1)) || is_last(i + w))
    })
}

fn numbers(desc: &str) -> Vec<i32> {
    let mut numbers = Vec::new();
    let mut in_brackets = false;
    for c in desc.chars() {
        match c {
            '[' => {
                in_brackets = true;
                numbers.push(0);
            }
            ']' => in_brackets = false,
            digit => {
                let digit = digit.to_digit(10).expect("a digit") as i32;
                match numbers.last_mut().filter(|_| in_brackets) {
                    Some(number) => *number = *number * 10 + digit,
                    None => numbers.push(digit),
                }
            }
        }
    }
    numbers
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(9).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        prop_assume!(c_can_solve(p, &desc));
        let state = start(p, &desc);
        let rust = Dominosa::solve(&state, &state, None)
            .map(|mv| encode_move::<Dominosa>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::dominosa(), &encode(p), &desc, 32).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

#[test]
fn aux_is_used_like_in_c() {
    let p = Dominosa::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let aux = aux.expect("generated with aux data");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::dominosa(), &encode(p), &desc, 32);
    for aux in [aux.clone(), aux.replace('L', "x"), aux.replace('T', ".")] {
        let rust = Dominosa::solve(&state, &state, Some(&aux))
            .map(|mv| encode_move::<Dominosa>(&mv))
            .map_err(|e| e.message().to_owned());
        assert_eq!(rust, c.solve(Some(&aux)), "{aux}");
    }
}

// ---------------------------------------------------------------------
// Play

/// The dominoes that the solver finds.
fn dominoes(p: Params, desc: &str) -> Vec<(i32, i32)> {
    let state = start(p, desc);
    let Move(steps) = Dominosa::solve(&state, &state, None).expect("never fails");
    let dominoes = steps.into_iter().filter_map(|step| match step {
        MoveStep::Domino(a, b) => Some((a as i32, b as i32)),
        _ => None,
    });
    dominoes.collect()
}

fn input(x: i32, y: i32, button: i32) -> Step {
    Step::Input { x, y, button }
}

/// A click between two squares.
fn click(p: Params, ts: i32, (a, b): (i32, i32), button: i32) -> Step {
    let w = p.n + 2;
    let middle = |square: i32| {
        (
            ts * 3 / 4 + square % w * ts + ts / 2,
            ts * 3 / 4 + square / w * ts + ts / 2,
        )
    };
    let ((x1, y1), (x2, y2)) = (middle(a), middle(b));
    input(x1 + (x2 - x1) * 2 / 5, y1 + (y2 - y1) * 2 / 5, button)
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;

fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x2000, 0x4000]);
    let keys: Vec<i32> = "0123456789aD".bytes().map(i32::from).collect();
    let base = prop_oneof![
        10 => prop::sample::select(vec![LEFT, RIGHT]),
        1 => 0x200..=0x208,
        10 => 0x209..=0x20c,
        8 => prop::sample::select(vec![0x20d, 0x20e]),
        4 => prop::sample::select(keys),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x0d]),
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let solvable = c_can_solve(p, desc);
    let dominoes = if solvable {
        dominoes(p, desc)
    } else {
        Vec::new()
    };
    let (w, h) = (p.n + 2, p.n + 1);
    let one = |text: String| vec![Step::Execute(text)];

    let anywhere = (
        -2..ts * w + ts * 3 / 2 + 2,
        -2..ts * h + ts * 3 / 2 + 2,
        button(),
    )
        .prop_map(|(x, y, button)| vec![input(x, y, button)]);
    let solve = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if dominoes.is_empty() {
            return Vec::new();
        }
        let first = first.index(dominoes.len());
        let some = &dominoes[first..dominoes.len().min(first + count)];
        some.iter().map(|&pair| click(p, ts, pair, LEFT)).collect()
    });
    let raw = (0..w * h, any::<bool>(), any::<bool>()).prop_map(move |(a, is_line, is_below)| {
        let kind = if is_line { 'E' } else { 'D' };
        one(format!("{kind}{a},{}", a + if is_below { w } else { 1 }))
    });
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;;",
        ";S",
        "SS",
        "S;S",
        "D",
        "D0",
        "D0,",
        "D0,1",
        "D0,1;",
        "D0,1;;",
        "D 0, 1",
        "D+0,1",
        "D0 ,1",
        "D1,0",
        "D0,0",
        "D0,2",
        "D-1,0",
        "D0,1x",
        "D0,1;D1,2",
        "D0,1;E1,2",
        "E0,1",
        "E0,1;E0,1",
        "E0,1;D0,1",
        "E1,0",
        "E0,99999",
        "E0,2",
        "S;D0,1;E0,1",
        "D99999999999,0",
        "d0,1",
        "X",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let whole = Just(if solvable {
        vec![Step::Solve]
    } else {
        Vec::new()
    });
    let step = prop_oneof![
        24 => anywhere,
        1 => whole,
        4 => solve,
        8 => raw,
        3 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(2), 3 => any_params(6), 1 => any_params(12)],
            prop_oneof![1 => 1..=100_i32, 1 => Just(32)],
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

/// Clicks, and keys from the top left corner: both end with C's flash. A line
/// and a highlighted number go away on the way.
#[test]
fn winning_matches_c() {
    let ts = 32;
    for (_, &p) in Dominosa::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let dominoes = dominoes(p, &desc);
            let mut clicked = pair(p, &desc, ts).expect("same start");
            clicked
                .run(&[click(p, ts, dominoes[0], RIGHT), input(0, 0, 0x32)])
                .expect("same play");
            for &pair in &dominoes {
                clicked.run(&[click(p, ts, pair, LEFT)]).expect("same play");
            }
            assert_eq!(
                Dominosa::status(&clicked.rust.cur),
                GameStatus::Won,
                "{p:?}"
            );

            let mut typed = pair(p, &desc, ts).expect("same start");
            typed.run(&[input(0, 0, 0x20c)]).expect("shows the cursor");
            // The first key also moves it.
            let mut cursor = (1, 0);
            for &(a, b) in &dominoes {
                let w = p.n + 2;
                let to = (a % w + b % w, a / w + b / w);
                let mut keys = Vec::new();
                for (from, to, back, forth) in [
                    (cursor.0, to.0, 0x20b, 0x20c),
                    (cursor.1, to.1, 0x209, 0x20a),
                ] {
                    let key = if to < from { back } else { forth };
                    keys.extend(vec![input(0, 0, key); from.abs_diff(to) as usize]);
                }
                keys.push(input(0, 0, 0x20d));
                typed.run(&keys).expect("same keys");
                cursor = to;
            }
            assert_eq!(Dominosa::status(&typed.rust.cur), GameStatus::Won, "{p:?}");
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
        steps in prop::collection::vec((-2..310_i32, -2..280_i32, button()), 0..60),
    ) {
        let mut c = CMidend::new(CGame::dominosa(), &seed, true);
        let mut r = Midend::<Dominosa>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(304, 272, false, 1.0);
        r.size(304, 272, false, 1.0);
        for (x, y, button) in steps {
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
        ["6", "1"],
        ["3", "0"],
        ["1", "3"],
        ["2", "2"],
        ["4", "2"],
        ["11", "4"],
        ["0", "1"],
        ["-1", "1"],
        ["99999", "4"],
        [" 5x", "1"],
    ] {
        let mut c = CMidend::new(CGame::dominosa(), b"dialog", true);
        let mut r = Midend::<Dominosa>::new(b"dialog", true, MidendOptions::default());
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
