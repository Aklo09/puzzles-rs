//! Differential tests: the Rust `unequal` module against C's `unequal.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, some larger sizes, and random
//!   parameters, give C's description and solution; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with a number changed or taken away, and on
//!   arbitrary ones: the same move or error.
//! * Play: random scripts of clicks on squares, signs and bars, all keys, parts of the
//!   solution, raw moves and junk, on generated and on arbitrary puzzles, also with more
//!   than nine numbers, compared step by step by the shared driver (`common/mod.rs`).
//!   The port's own colour is turned back into C's.
//! * Winning by typing and by the cursor keys, with the flash.
//! * Draw traces up to 32 pixels a tile. Above, lines are wider than C's; the size,
//!   the cursor's place and what clicks do still match.
//! * The Custom dialog, the preference, and play, through both mid-ends.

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
use puzzles_games::unequal::{Difficulty, Mode, Move, Params, State, Unequal};

fn encode(p: Params) -> String {
    Unequal::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Unequal::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Unequal::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Unequal>, TestCaseError> {
    Pair::with_c_colours(CGame::unequal(), &p, desc, tilesize, C_COLOURS)
}

/// C's colour for each of the port's: bars have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 1];

const DIFFICULTIES: [Difficulty; 5] = [
    Difficulty::Trivial,
    Difficulty::Easy,
    Difficulty::Tricky,
    Difficulty::Extreme,
    Difficulty::Recursive,
];

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Unequal::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::unequal().presets());
    assert_eq!(rust.len(), 12);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof!["[0-9]{0,9}a?(d[a-z]?)?[a-z ,:-]{0,2}", "[0-9]{1,2}a?d[tekxr]"],
        full: bool,
    ) {
        let c = CGame::unequal();
        let mut p = Unequal::default_params();
        Unequal::decode_params(&mut p, &s);
        // C reads the letter of an unknown difficulty from outside its list.
        let full_text = full && p.difficulty.is_some();
        prop_assert_eq!(Unequal::encode_params(&p, full_text), c.encode_params(&s, full_text));
        let rust = Unequal::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Sizes and difficulties for which puzzles are quickly found.
fn any_params(most: i32) -> impl Strategy<Value = Params> {
    let mode = prop::sample::select(vec![Mode::Unequal, Mode::Adjacent]);
    let difficulty = prop::sample::select(DIFFICULTIES.to_vec());
    (3..=most, mode, difficulty).prop_map(|(size, mode, difficulty)| {
        let mut p = Params {
            size,
            mode,
            difficulty: Some(difficulty),
        };
        if Unequal::validate_params(&p, true).is_err() {
            p.difficulty = Some(Difficulty::Easy);
        }
        p
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Unequal::presets().presets() {
        for seed in 0..15 {
            let seed = format!("{seed}");
            let c = CGame::unequal().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

/// Sizes above those of the presets take longer.
#[test]
fn large_sizes_generate_c_descriptions() {
    for id in ["8de", "8adk", "9dt", "10de", "11ade", "12ade"] {
        let mut p = Unequal::default_params();
        Unequal::decode_params(&mut p, id);
        let c = CGame::unequal().new_desc(id, b"1", true);
        assert_eq!(rust_desc(p, b"1"), c, "{id}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(5), seed in seed()) {
        let c = CGame::unequal().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// Numbers that can clash, with signs that point one way, or bars.
fn arbitrary_puzzle(
    sizes: std::ops::RangeInclusive<i32>,
) -> impl Strategy<Value = (Params, String)> {
    (sizes, any_params(5)).prop_flat_map(|(size, p)| {
        let p = Params {
            size,
            difficulty: Some(Difficulty::Easy),
            ..p
        };
        let area = (size * size) as usize;
        let number = prop_oneof![9 => Just(0), 1 => 1..=size];
        // Between a square and the next: nothing, or a clue that one of them has.
        let clue = prop_oneof![4 => Just(0_u8), 1 => Just(1), 1 => Just(2)];
        (
            prop::collection::vec(number, area),
            prop::collection::vec([clue.clone(), clue], area),
        )
            .prop_map(move |(numbers, clues)| {
                let mut letters = vec![String::new(); area];
                let row = size as usize;
                for (at, clue) in clues.into_iter().enumerate() {
                    let ends = [
                        (at % row + 1 < row, at + 1, "RL"),
                        (at + row < area, at + row, "DU"),
                    ];
                    for (clue, (is_inside, next, names)) in clue.into_iter().zip(ends) {
                        let is_both = p.mode == Mode::Adjacent;
                        if clue > 0 && is_inside {
                            if clue == 1 || is_both {
                                letters[at].push_str(&names[..1]);
                            }
                            if clue == 2 || is_both {
                                letters[next].push_str(&names[1..]);
                            }
                        }
                    }
                }
                let squares = numbers.iter().zip(letters).map(|(n, l)| format!("{n}{l},"));
                (p, squares.collect())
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
        let mut squares: Vec<_> = desc.split_terminator(',').map(str::to_owned).collect();
        let at = at.index(squares.len());
        let clues = squares[at].trim_start_matches(|c: char| c.is_ascii_digit());
        squares[at] = format!("{}{clues}", number.min(p.size));
        (p, squares.join(","))
    })
}

fn any_puzzle() -> impl Strategy<Value = (Params, String)> {
    prop_oneof![
        1 => arbitrary_puzzle(3..=5),
        1 => arbitrary_puzzle(9..=12),
        4 => generated_puzzle(5),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_puzzle(),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "a", "b", "z", "0", "1", "9", ",", ",,", "0,", ",0", "U", "R", "D", "L", "RL", "-1",
            " ", "A", "_", "`", "{", "33",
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
        let rust = Unequal::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::unequal().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }

    /// Whatever the player put in the squares, only the puzzle counts. Large puzzles
    /// with few clues would take for ever.
    #[test]
    fn solver_matches(
        (p, desc) in prop_oneof![arbitrary_puzzle(3..=4), generated_puzzle(5)],
        first in 1..=3,
    ) {
        let original = start(p, &desc);
        let mut c = CSession::new(CGame::unequal(), &encode(p), &desc, 32);
        let text = format!("R0,0,{first}");
        let mv = Unequal::decode_move(&original, &text).expect("a move");
        let next = Unequal::execute_move(&mut GameCtx::new(), &original, &mv);
        prop_assert_eq!(next.is_some(), c.execute(&text));
        let current = next.expect("in the grid");
        let rust = Unequal::solve(&original, &current, None)
            .map(|mv| encode_move::<Unequal>(&mv))
            .map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.solve(None), "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// The numbers that the solver finds, row by row, or none.
fn solution(p: Params, desc: &str) -> Vec<((i32, i32), i32)> {
    if p.size > 7 {
        return Vec::new();
    }
    let state = start(p, desc);
    let Ok(Move::Solve(numbers)) = Unequal::solve(&state, &state, None) else {
        return Vec::new();
    };
    let squares = (0..).map(|at: i32| (at % p.size, at / p.size));
    squares.zip(numbers.into_iter().map(i32::from)).collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The middle of a square.
fn middle(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let gap = ts / 2;
    (gap + x * (ts + gap) + ts / 2, gap + y * (ts + gap) + ts / 2)
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;

/// The key that types a number.
fn digit(size: i32, n: i32) -> i32 {
    let shifted = if size > 9 { n - 1 } else { n };
    match (n, shifted) {
        (0, _) => 0x08,
        (_, 0..=9) => 0x30 + shifted,
        _ => 0x61 + shifted - 10,
    }
}

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let letters: Vec<i32> = "0123456789012345 aAbBcCmMhHxZ"
        .bytes()
        .map(i32::from)
        .collect();
    let base = prop_oneof![
        8 => 0x209..=0x20c,
        4 => (0x209..=0x20c).prop_map(|b| b | 0x2000),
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
    let mouse = || prop::sample::select(vec![LEFT, LEFT, RIGHT, 0x201]);
    let square = move || (0..w, 0..w);
    let far = (ts + ts / 2) * (w + 1) + 2;
    let anywhere = move || (-ts..far, -ts..far);
    let typed = (square(), mouse(), prop::collection::vec(0..=w, 1..4)).prop_map(
        move |(at, b, numbers)| {
            let keys = numbers
                .into_iter()
                .flat_map(|n| [input(middle(ts, at), b), input((0, 0), digit(w, n))]);
            keys.collect()
        },
    );
    let click = (anywhere(), mouse()).prop_map(|(at, b)| vec![input(at, b)]);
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
    let flags = prop_oneof![
        3 => (0..16).prop_map(|sides| sides << 10),
        1 => prop::sample::select(vec![-1, 1, 512, 1023, 1025, 16384, 17408, i32::MIN, i32::MAX]),
    ];
    let done = (-1..=w, -1..=w, flags).prop_map(move |(x, y, n)| one(format!("F{x},{y},{n}")));
    let numbers = prop::collection::vec(0..=w + 1, (w * w - 1) as usize..=(w * w + 1) as usize)
        .prop_map(move |numbers| {
            let c = |&n| char::from_u32(digit(w, n) as u32).expect("a character");
            one("S".to_owned() + &numbers.iter().map(c).collect::<String>())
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
        "H",
        "Hx",
        "h",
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
        "F0,0",
        "F0,0,1024x",
        "F 0, 0, 2048",
        "F-2147483648,2147483647,0",
        "X0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        8 => click,
        14 => typed,
        20 => press,
        // Large puzzles that can be anything would take for ever.
        1 => Just(if w > 7 { Vec::new() } else { vec![Step::Solve] }),
        4 => part,
        6 => raw,
        3 => done,
        1 => numbers,
        4 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            any_puzzle(),
            prop_oneof![1 => 1..=32_i32, 1 => Just(32), 1 => Just(24)],
        )
            .prop_flat_map(|((p, desc), ts)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), steps)
            }),
    ) {
        pair(p, &desc, tilesize)?.run(&steps.concat())?;
    }
}

/// Typing all numbers ends with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 32;
    for (_, &p) in Unequal::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let is_won = |pair: &Pair<Unequal>| Unequal::status(&pair.rust.cur) == GameStatus::Won;

            let mut typed = pair(p, &desc, ts).expect("same start");
            let mut moved = pair(p, &desc, ts).expect("same start");
            moved
                .run(&[input((0, 0), 0x20a)])
                .expect("shows the cursor");
            moved.run(&[input((0, 0), 0x209)]).expect("goes back up");
            let mut cursor = (0, 0);
            for (to, number) in solution(p, &desc) {
                let key = digit(p.size, number);
                let steps = [input(middle(ts, to), LEFT), input((0, 0), key)];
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
            assert!(is_won(&typed), "{p:?}");
            assert!(is_won(&moved), "{p:?}");
            // Any move takes that back.
            let mark = Step::Execute("F0,0,1024".to_owned());
            moved.run(&[mark]).expect("same play");
            assert!(!is_won(&moved), "{p:?}");
        }
    }
}

/// Above 32 pixels a tile lines are wider than C's, but the size of the picture,
/// where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    for id in ["4de", "5ade"] {
        let mut p = Unequal::default_params();
        Unequal::decode_params(&mut p, id);
        let (desc, _) = rust_desc(p, b"large");
        let state = start(p, &desc);
        for ts in [33, 48, 72, 97] {
            let mut c = CSession::new(CGame::unequal(), &encode(p), &desc, ts);
            let mut ui = Unequal::new_ui(None);
            assert_eq!(Unequal::compute_size(&p, ts, &ui), c.size(ts));
            let mut ds = Unequal::new_drawstate(&state);
            Unequal::set_size(&mut ds, &p, ts);
            let mut frame = RecordingDrawing::default();
            let mut dr = Drawing::new(&mut frame);
            Unequal::redraw(&mut dr, &mut ds, None, &state, 0, &ui, 0.0, 0.0);
            let side = c.size(ts).0 + ts;
            let step = ts as usize / 11;
            for y in (0..side).step_by(step) {
                for x in (0..side).step_by(step) {
                    for raw in [LEFT, 0x209 + (x + y) % 4, RIGHT, 0x20d, LEFT] {
                        let button = Button::from_raw(raw).expect("a button");
                        let rust = match Unequal::interpret_move(&state, &mut ui, &ds, x, y, button)
                        {
                            MoveResult::Unused => CMoveResult::Unused,
                            MoveResult::NoEffect => CMoveResult::NoEffect,
                            MoveResult::UiUpdate => CMoveResult::UiUpdate,
                            MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Unequal>(&mv)),
                        };
                        assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                        let cursor = Unequal::cursor_location(&ui, &ds, &state, &p);
                        assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                    }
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
    ) {
        let mut c = CMidend::new(CGame::unequal(), &seed, true);
        let mut r = Midend::<Unequal>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(350, 350, false, 1.0);
        r.size(350, 350, false, 1.0);

        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        let mut values = Vec::new();
        for item in &mut config {
            if let ConfigValue::Bool(value) = &mut item.value
                && item.keyword == Some("pencil-keep-highlight")
            {
                *value = keeps_highlight;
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
        ["0", "4", "1"],
        ["1", "5", "2"],
        ["1", "4", "1"],
        ["1", "4", "2"],
        ["0", "3", "4"],
        ["0", "2", "0"],
        ["0", "10", "0"],
        ["1", "33", "0"],
        ["0", "99999", "1"],
        ["0", " 5x", "3"],
        ["0", "", "0"],
        ["1", "-1", "1"],
    ] {
        let mut c = CMidend::new(CGame::unequal(), b"dialog", true);
        let mut r = Midend::<Unequal>::new(b"dialog", true, MidendOptions::default());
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
