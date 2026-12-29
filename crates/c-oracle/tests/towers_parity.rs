//! Differential tests: the Rust `towers` module against C's `towers.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, some larger sizes, and random
//!   parameters, give C's description and solution; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with a number or a height changed or
//!   taken away, and on arbitrary ones: the same move or error.
//! * Play: random scripts of clicks on squares, towers and numbers, all keys, parts
//!   of the solution, raw moves and junk, on generated and on arbitrary puzzles,
//!   compared step by step by the shared driver (`common/mod.rs`). The port's own
//!   colours are turned back into C's.
//! * Winning by typing and by the cursor keys, with the flash.
//! * Draw traces up to 48 pixels a tile. Above, lines are wider than C's; the size,
//!   the cursor's place and what clicks do still match.
//! * The Custom dialog, the preferences, and play, through both mid-ends.

use std::fmt::Write as _;

use crate::common::{CColours, Pair, Step, encode as encode_move};
use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{Drawing, RecordingDrawing};
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::towers::{Difficulty, Move, Params, State, Towers};

fn encode(p: Params) -> String {
    Towers::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Towers::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Towers::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Towers>, TestCaseError> {
    Pair::with_c_colours(CGame::towers(), &p, desc, tilesize, C_COLOURS)
}

/// C's colour for each of the port's: numbers, given heights and the sides of towers
/// have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 1, 0, 0];

const DIFFICULTIES: [Difficulty; 4] = [
    Difficulty::Easy,
    Difficulty::Hard,
    Difficulty::Extreme,
    Difficulty::Unreasonable,
];

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Towers::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::towers().presets());
    assert_eq!(rust.len(), 7);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof!["[0-9]{0,9}(d[a-z]?)?[a-z ,:-]{0,2}", "[0-9]{1,2}d[ehxu]"],
        full: bool,
    ) {
        let c = CGame::towers();
        let mut p = Towers::default_params();
        Towers::decode_params(&mut p, &s);
        // C reads the letter of an unknown difficulty from outside its list.
        let full_text = full && p.difficulty.is_some();
        prop_assert_eq!(Towers::encode_params(&p, full_text), c.encode_params(&s, full_text));
        let rust = Towers::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Sizes and difficulties for which puzzles are quickly found.
fn any_params(most: i32) -> impl Strategy<Value = Params> {
    (3..=most, prop::sample::select(DIFFICULTIES.to_vec())).prop_map(|(size, difficulty)| Params {
        size,
        difficulty: Some(difficulty),
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Towers::presets().presets() {
        for seed in 0..40 {
            let seed = format!("{seed}");
            let c = CGame::towers().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

/// Sizes above those of the presets take longer.
#[test]
fn large_sizes_generate_c_descriptions() {
    for id in ["7de", "7dh", "7dx", "8de", "8dh", "9de"] {
        let mut p = Towers::default_params();
        Towers::decode_params(&mut p, id);
        for seed in ["1", "2"] {
            let c = CGame::towers().new_desc(id, seed.as_bytes(), true);
            assert_eq!(rust_desc(p, seed.as_bytes()), c, "{id} seed {seed}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(6), seed in seed()) {
        let c = CGame::towers().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// Any grid up to 4 × 4, with numbers and heights that can clash.
fn arbitrary_puzzle() -> impl Strategy<Value = (Params, String)> {
    any_params(4).prop_flat_map(|p| {
        let area = (p.size * p.size) as usize;
        let number = prop_oneof![5 => Just(0), 2 => 1..=p.size];
        let height = prop_oneof![9 => Just(0), 1 => 1..=p.size];
        (
            prop::collection::vec(number, 4 * p.size as usize),
            prop::option::of(prop::collection::vec(height, area)),
        )
            .prop_map(move |(numbers, given)| {
                let numbers = numbers.iter().map(|&n| match n {
                    0 => String::new(),
                    n => n.to_string(),
                });
                let mut desc = numbers.collect::<Vec<_>>().join("/");
                if let Some(given) = given {
                    desc.push(',');
                    for height in given {
                        let _ = match height {
                            0 => write!(desc, "a"),
                            height => write!(desc, "_{height}_"),
                        };
                    }
                }
                (p, desc)
            })
    })
}

/// A generated puzzle, sometimes with a number changed or taken away.
fn generated_puzzle(most: i32) -> impl Strategy<Value = (Params, String)> {
    let change = prop::option::of((any::<prop::sample::Index>(), 0..=6_i32));
    (any_params(most), seed(), change).prop_map(|(p, seed, change)| {
        let desc = rust_desc(p, &seed).0;
        let Some((at, number)) = change else {
            return (p, desc);
        };
        let (numbers, given) = desc.split_once(',').unwrap_or((&desc, ""));
        let mut numbers: Vec<_> = numbers.split('/').map(str::to_owned).collect();
        let at = at.index(numbers.len());
        numbers[at] = match number.min(p.size) {
            0 => String::new(),
            n => n.to_string(),
        };
        let numbers = numbers.join("/");
        let comma = if given.is_empty() { "" } else { "," };
        (p, format!("{numbers}{comma}{given}"))
    })
}

fn any_puzzle() -> impl Strategy<Value = (Params, String)> {
    prop_oneof![1 => arbitrary_puzzle(), 2 => generated_puzzle(6)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_puzzle(),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "a", "b", "z", "0", "1", "9", ",", "/", "//", ",a", ",1", "/1", "-1", " ", "A", "_",
            "`", "{",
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
        let rust = Towers::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::towers().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }

    /// Whatever the player put in the squares, only the puzzle counts.
    #[test]
    fn solver_matches((p, desc) in any_puzzle(), first in 1..=3) {
        let original = start(p, &desc);
        let mut c = CSession::new(CGame::towers(), &encode(p), &desc, 32);
        let mut current = original.clone();
        let text = format!("R0,0,{first}");
        let mv = Towers::decode_move(&current, &text).expect("a move");
        let next = Towers::execute_move(&mut GameCtx::new(), &current, &mv);
        prop_assert_eq!(next.is_some(), c.execute(&text));
        current = next.unwrap_or(current);
        let rust = Towers::solve(&original, &current, None)
            .map(|mv| encode_move::<Towers>(&mv))
            .map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.solve(None), "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// The heights that the solver finds, row by row, or none.
fn solution(p: Params, desc: &str) -> Vec<((i32, i32), i32)> {
    let state = start(p, desc);
    let Ok(Move::Solve(heights)) = Towers::solve(&state, &state, None) else {
        return Vec::new();
    };
    let squares = (0..).map(|at: i32| (at % p.size, at / p.size));
    squares.zip(heights.into_iter().map(i32::from)).collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The middle of a square, or of a number around the grid.
fn middle(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let border = ts * 9 / 8;
    (border + x * ts + ts / 2, border + y * ts + ts / 2)
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let letters: Vec<i32> = "12345678901234mMx".bytes().map(i32::from).collect();
    let base = prop_oneof![
        8 => 0x209..=0x20c,
        6 => prop::sample::select(vec![0x20d, 0x20e]),
        12 => prop::sample::select(letters),
        2 => prop::sample::select(vec![0x08, 0x1b, 0x0d]),
        // Any button, pressed, dragged or let go.
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let solution = solution(p, desc);
    let w = p.size;
    let mouse = || prop::sample::select(vec![LEFT, LEFT, RIGHT]);
    let square = move || (0..w, 0..w);
    let anywhere = move || (-ts..ts * (w + 3) + 2, -ts..ts * (w + 3) + 2);

    // Near the edges of squares, where towers lean over others.
    let near = (0..=w, 0..=w, -ts / 2..=ts / 2, -ts / 2..=ts / 2, mouse()).prop_map(
        move |(x, y, dx, dy, b)| {
            let border = ts * 9 / 8;
            vec![input((border + x * ts + dx, border + y * ts + dy), b)]
        },
    );
    let around =
        (-1..=w, -1..=w, mouse()).prop_map(move |(x, y, b)| vec![input(middle(ts, (x, y)), b)]);
    let digit = |n: i32| input((0, 0), n + 0x30);
    let typed = (square(), mouse(), prop::collection::vec(0..=w, 1..4)).prop_map(
        move |(at, b, heights)| {
            let keys = heights
                .into_iter()
                .flat_map(|n| [input(middle(ts, at), b), digit(n)]);
            keys.collect()
        },
    );
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let part = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if solution.is_empty() {
            return Vec::new();
        }
        let first = first.index(solution.len());
        let some = &solution[first..solution.len().min(first + count)];
        let place = |&((x, y), n): &((i32, i32), i32)| Step::Execute(format!("R{x},{y},{n}"));
        some.iter().map(place).collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let raw = (
        prop::sample::select(vec!['P', 'R']),
        -1..=w,
        -1..=w,
        -1..=w + 1,
    )
        .prop_map(move |(kind, x, y, n)| one(format!("{kind}{x},{y},{n}")));
    let done = (-1..=w + 1, -1..=w + 1).prop_map(move |(x, y)| one(format!("D{x},{y}")));
    let heights = prop::collection::vec(0..=w + 1, (w * w - 1) as usize..=(w * w + 1) as usize)
        .prop_map(move |heights| {
            one(heights
                .iter()
                .fold("S".to_owned(), |s, n| s + &n.to_string()))
        });
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S1",
        "S123231312",
        "S123231312;",
        "M",
        "Mx",
        "M;R0,0,1",
        "m",
        "R0,0,1x",
        "R 0, 1, 2",
        "R0 ,1,2",
        "R+0,1,2",
        "R0,1",
        "P0,1",
        "P0,0,0",
        "R0,0,0",
        "R0,0,-1",
        "R0,0,257",
        "P0,0,64",
        "P0,0,4294967297",
        "D0,-1x",
        "D 0,-1",
        "D0",
        "D-1,-1",
        "D-2147483648,2147483647",
        "X0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        10 => near,
        4 => around,
        14 => typed,
        20 => press,
        1 => Just(vec![Step::Solve]),
        4 => part,
        6 => raw,
        3 => done,
        1 => heights,
        3 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            any_puzzle(),
            prop_oneof![1 => 1..=48_i32, 1 => Just(48), 1 => Just(32)],
        )
            .prop_flat_map(|((p, desc), ts)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), steps)
            }),
    ) {
        pair(p, &desc, tilesize)?.run(&steps.concat())?;
    }
}

/// Typing all heights ends with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 48;
    for (_, &p) in Towers::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let is_won = |pair: &Pair<Towers>| Towers::status(&pair.rust.cur) == GameStatus::Won;

            let mut typed = pair(p, &desc, ts).expect("same start");
            let mut moved = pair(p, &desc, ts).expect("same start");
            moved
                .run(&[input((0, 0), 0x20a)])
                .expect("shows the cursor");
            moved.run(&[input((0, 0), 0x209)]).expect("goes back up");
            let mut cursor = (0, 0);
            for (to, height) in solution(p, &desc) {
                let key = height + 0x30;
                // The middle of the bottom is part of the square, whatever its height.
                let (x, y) = middle(ts, to);
                let steps = [input((x, y), LEFT), input((0, 0), key)];
                typed.run(&steps).expect("same play");

                let mut keys = Vec::new();
                for (from, to, back, forth) in [
                    (cursor.0, to.0, 0x20b, 0x20c),
                    (cursor.1, to.1, 0x209, 0x20a),
                ] {
                    let arrow = if to < from { back } else { forth };
                    keys.extend(vec![input((0, 0), arrow); from.abs_diff(to) as usize]);
                }
                keys.push(input((0, 0), key));
                moved.run(&keys).expect("same keys");
                cursor = to;
            }
            assert!(is_won(&moved), "{p:?}");
            // It stays won.
            let clear = Step::Execute("P0,0,0".to_owned());
            moved.run(&[clear]).expect("same play");
            assert!(is_won(&moved), "{p:?}");
        }
    }
}

/// Above 48 pixels a tile lines are wider than C's, but the size of the picture,
/// where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let mut p = Towers::default_params();
    p.size = 4;
    let (desc, aux) = rust_desc(p, b"large");
    let mut state = start(p, &desc);
    let solve = Towers::decode_move(&state, &aux.expect("a solution")).expect("a move");
    state = Towers::execute_move(&mut GameCtx::new(), &state, &solve).expect("fits");
    for ts in [49, 72, 96, 144] {
        let mut c = CSession::new(CGame::towers(), &encode(p), &desc, ts);
        assert!(c.execute(&encode_move::<Towers>(&solve)));
        let mut ui = Towers::new_ui(None);
        assert_eq!(Towers::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Towers::new_drawstate(&state);
        Towers::set_size(&mut ds, &p, ts);
        let mut frame = RecordingDrawing::default();
        let mut dr = Drawing::new(&mut frame);
        Towers::redraw(&mut dr, &mut ds, None, &state, 0, &ui, 0.0, 0.0);
        let step = ts as usize / 11;
        for y in (0..ts * (p.size + 3)).step_by(step) {
            for x in (0..ts * (p.size + 3)).step_by(step) {
                for raw in [LEFT, 0x209 + (x + y) % 4, RIGHT, 0x20d, LEFT] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Towers::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Towers>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Towers::cursor_location(&ui, &ds, &state, &p);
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
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            ((-2..350_i32, -2..350_i32), prop_oneof![key(), Just(LEFT), Just(RIGHT)]),
            0..60,
        ),
        keeps_highlight: bool,
        appearance in 0..2_usize,
    ) {
        let mut c = CMidend::new(CGame::towers(), &seed, true);
        let mut r = Midend::<Towers>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(350, 350, false, 1.0);
        r.size(350, 350, false, 1.0);

        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        let mut values = Vec::new();
        for item in &mut config {
            match (&mut item.value, item.keyword) {
                (ConfigValue::Bool(value), Some("pencil-keep-highlight")) => {
                    *value = keeps_highlight;
                }
                (ConfigValue::Choices { selected, .. }, Some("appearance")) => {
                    *selected = appearance;
                }
                _ => {}
            }
            values.push(match &item.value {
                ConfigValue::Bool(value) => usize::from(*value).to_string(),
                ConfigValue::Choices { selected, .. } => selected.to_string(),
                ConfigValue::String(_) => unreachable!("no text"),
            });
        }
        r.set_config(ConfigKind::Prefs, &config).expect("accepted");
        let values: Vec<&str> = values.iter().map(String::as_str).collect();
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
        ["4", "0"],
        ["5", "1"],
        ["5", "3"],
        ["3", "3"],
        ["2", "0"],
        ["9", "0"],
        ["10", "0"],
        ["99999", "1"],
        [" 5x", "2"],
        ["", "0"],
        ["-1", "1"],
    ] {
        let mut c = CMidend::new(CGame::towers(), b"dialog", true);
        let mut r = Midend::<Towers>::new(b"dialog", true, MidendOptions::default());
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
