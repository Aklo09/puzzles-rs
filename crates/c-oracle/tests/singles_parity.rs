//! Differential tests: the Rust `singles` module against C's `singles.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary strings.
//! * Generation: every preset over many seeds, some larger sizes, and random parameters,
//!   give C's description; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with a number changed, and on arbitrary
//!   numbers, with some marks there already: the same move or error.
//! * Play: random scripts of clicks, all keys, parts of the solution, raw moves and junk,
//!   on generated and on arbitrary puzzles, compared step by step by the shared driver
//!   (`common/mod.rs`).
//! * Winning by clicks and by the cursor keys, with the flash.
//! * Draw traces below 48 pixels a tile. From there on, some lines are wider than C's;
//!   the size, the cursor's place and what clicks do still match.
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
use puzzles_games::singles::{Difficulty, Mark, Params, Singles, State};

/// C's colour for each of the port's: numbers, circles, and the cursor on black squares
/// have their own (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 2, 3, 3, 3, 5, 6, 7, 7, 8];

fn encode(p: Params) -> String {
    Singles::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> String {
    let new = Singles::new_desc(&p, &mut RandomState::new(seed), true);
    assert_eq!(new.aux, None);
    new.desc
}

fn c_desc(params: &str, seed: &[u8]) -> String {
    CGame::singles().new_desc(params, seed, true).0
}

fn start(p: Params, desc: &str) -> State {
    Singles::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Singles>, TestCaseError> {
    Pair::with_c_colours(CGame::singles(), &p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Singles::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::singles().presets());
    assert_eq!(rust.len(), 10);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            "[0-9]{0,9}(x[0-9]{0,9})?(d[a-z]?)?[a-z ,:-]{0,2}",
            "[0-9]{1,2}(x[0-9]{1,2})?d[ek]",
        ],
        full: bool,
    ) {
        let c = CGame::singles();
        let mut p = Singles::default_params();
        Singles::decode_params(&mut p, &s);
        prop_assert_eq!(Singles::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Singles::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

fn any_params(most: i32) -> impl Strategy<Value = Params> {
    let difficulty = prop::sample::select(vec![Difficulty::Easy, Difficulty::Tricky]);
    (2..=most, 2..=most, difficulty).prop_map(|(w, h, difficulty)| Params {
        w,
        h,
        difficulty: Some(difficulty),
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Singles::presets().presets() {
        for seed in 0..40 {
            let seed = format!("{seed}");
            let c = c_desc(&encode(p), seed.as_bytes());
            assert_eq!(
                rust_desc(p, seed.as_bytes()),
                c,
                "{} seed {seed}",
                encode(p)
            );
        }
    }
}

/// With numbers above 9 and 35, which are letters. Grids of 40 squares and more by two
/// can take minutes, in C as here.
#[test]
fn large_sizes_generate_c_descriptions() {
    for id in [
        "15x15de", "14x16dk", "20x7de", "4x20dk", "2x15de", "3x20de", "38x3dk",
    ] {
        let mut p = Singles::default_params();
        Singles::decode_params(&mut p, id);
        for seed in ["1", "2"] {
            let c = c_desc(id, seed.as_bytes());
            assert_eq!(rust_desc(p, seed.as_bytes()), c, "{id} seed {seed}");
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(9), seed in seed()) {
        prop_assert_eq!(rust_desc(p, &seed), c_desc(&encode(p), &seed), "{}", encode(p));
    }
}

/// Any numbers. With fewer of them, more are equal.
fn arbitrary_puzzle() -> impl Strategy<Value = (Params, String)> {
    (any_params(6), 1..=6_i32).prop_flat_map(|(p, largest)| {
        let largest = largest.min(p.w.max(p.h)) as u32;
        let number = (1..=largest).prop_map(|n| char::from_digit(n, 10).expect("a digit"));
        let numbers = prop::collection::vec(number, (p.w * p.h) as usize);
        (Just(p), numbers.prop_map(String::from_iter))
    })
}

/// A generated puzzle, sometimes with a number changed.
fn generated_puzzle(most: i32) -> impl Strategy<Value = (Params, String)> {
    let change = prop::option::weighted(0.3, any::<(prop::sample::Index, prop::sample::Index)>());
    (any_params(most), seed(), change).prop_map(|(p, seed, change)| {
        let mut desc = rust_desc(p, &seed);
        if let Some((to, from)) = change {
            let from = from.index(desc.len());
            let number = desc[from..=from].to_owned();
            let to = to.index(desc.len());
            desc.replace_range(to..=to, &number);
        }
        (p, desc)
    })
}

fn any_puzzle() -> impl Strategy<Value = (Params, String)> {
    prop_oneof![1 => arbitrary_puzzle(), 2 => generated_puzzle(8)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_puzzle(),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "0", "1", "2", "8", "9", "a", "z", "A", "Z", " ", "-", ",", "12", "{", "@",
        ]),
    ) {
        let mut desc = desc;
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert_str(at, text),
            2 | 3 if at < desc.len() => desc.replace_range(at..=at, text),
            _ => {}
        }
        let rust = Singles::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::singles().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }

    /// Solve starts from the marks that are there, and from none if they are in the way.
    #[test]
    fn solver_matches(
        (p, desc) in any_puzzle(),
        marks in prop::collection::vec((any::<prop::sample::Index>(), any::<bool>()), 0..6),
        from_solution: bool,
    ) {
        let original = start(p, &desc);
        let mut c = CSession::new(CGame::singles(), &encode(p), &desc, 32);
        let mut current = original.clone();
        let solution = solution(p, &desc);
        for (at, is_black) in marks {
            let text = if from_solution && !solution.is_empty() {
                let ((x, y), mark) = solution[at.index(solution.len())];
                format!("{}{x},{y}", letter(mark))
            } else {
                let at = at.index(desc.len()) as i32;
                format!("{}{},{}", if is_black { 'B' } else { 'C' }, at % p.w, at / p.w)
            };
            let mv = Singles::decode_move(&current, &text).expect("a move");
            current = Singles::execute_move(&mut GameCtx::new(), &current, &mv).expect("fits");
            prop_assert!(c.execute(&text));
        }
        let rust = Singles::solve(&original, &current, None)
            .map(|mv| encode_move::<Singles>(&mv))
            .map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.solve(None), "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

const fn letter(mark: Mark) -> char {
    match mark {
        Mark::Black => 'B',
        Mark::Circle => 'C',
    }
}

/// The marks that the solver finds, column by column, or none.
fn solution(p: Params, desc: &str) -> Vec<((i32, i32), Mark)> {
    let state = start(p, desc);
    let Ok(mv) = Singles::solve(&state, &state, None) else {
        return Vec::new();
    };
    let mark = |mark: Option<Mark>| mark.expect("no marks to take away");
    mv.changes
        .into_iter()
        .map(|change| (change.square, mark(change.mark)))
        .collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The middle of a square, which can be outside the grid.
fn middle(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let border = ts / 2;
    (border + x * ts + ts / 2, border + y * ts + ts / 2)
}

const LEFT: i32 = 0x200;
const MIDDLE: i32 = 0x201;
const RIGHT: i32 = 0x202;

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let base = prop_oneof![
        10 => 0x209..=0x20c,
        10 => prop::sample::select(vec![0x20d, 0x20e]),
        2 => prop::sample::select(vec![0x08, 0x1b, 0x0d, 0x20, 0x31, 0x62]),
        // Any button, pressed, dragged or let go.
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let solution = solution(p, desc);
    let (w, h) = (p.w, p.h);
    let mouse = || prop::sample::select(vec![LEFT, LEFT, LEFT, RIGHT, RIGHT, MIDDLE]);
    let anywhere = move || (-ts..ts * (w + 2) + 2, -ts..ts * (h + 2) + 2);

    // Near the edges of squares.
    let near = (0..=w, 0..=h, -ts / 2..=ts / 2, -ts / 2..=ts / 2, mouse()).prop_map(
        move |(x, y, dx, dy, b)| {
            let border = ts / 2;
            vec![input((border + x * ts + dx, border + y * ts + dy), b)]
        },
    );
    let around =
        (-1..=w, -1..=h, mouse()).prop_map(move |(x, y, b)| vec![input(middle(ts, (x, y)), b)]);
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let part = (any::<prop::sample::Index>(), 1..30_usize).prop_map(move |(first, count)| {
        if solution.is_empty() {
            return Vec::new();
        }
        let first = first.index(solution.len());
        let some = &solution[first..solution.len().min(first + count)];
        let place = |&((x, y), mark): &((i32, i32), Mark)| {
            Step::Execute(format!("{}{x},{y}", letter(mark)))
        };
        some.iter().map(place).collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let change = (
        prop::sample::select(vec!['B', 'B', 'C', 'E']),
        -1..=w,
        -1..=h,
    )
        .prop_map(|(kind, x, y)| format!("{kind}{x},{y}"));
    let raw = (
        prop::collection::vec(change, 1..5),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(move |(changes, is_solve, ends)| {
            let start = if is_solve { "S;" } else { "" };
            one(format!(
                "{start}{}{}",
                changes.join(";"),
                if ends { ";" } else { "" }
            ))
        });
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;S",
        "SB0,0",
        ";",
        ";B0,0",
        "B0,0;;",
        "B 0, 1",
        "B0 ,1",
        "C+0,1",
        "B0",
        "B0,",
        "B0,0x",
        "b0,0",
        "B0,0;S;C1,1",
        "B4294967296,0",
        "E0,0;E0,0",
        "X",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        12 => near,
        8 => around,
        24 => press,
        1 => Just(vec![Step::Solve]),
        5 => part,
        6 => raw,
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
            prop_oneof![2 => 1..=MOST, 1 => Just(32), 1 => Just(MOST)],
        )
            .prop_flat_map(|((p, desc), ts)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), steps)
            }),
    ) {
        pair(p, &desc, tilesize)?.run(&steps.concat())?;
    }

    /// Numbers with two digits, which are smaller.
    #[test]
    fn long_numbers_match(seed in seed(), tilesize in 1..=MOST, shows: bool) {
        let mut p = Singles::default_params();
        Singles::decode_params(&mut p, "13x3de");
        let mut pair = pair(p, &rust_desc(p, &seed), tilesize)?;
        let mut steps = vec![Step::Solve];
        if shows {
            steps.push(input((-1, -1), LEFT));
        }
        pair.run(&steps)?;
    }
}

/// The largest tile size at which the port draws the same as C.
const MOST: i32 = 47;

/// Marking all squares ends with C's flash. Only the black ones are needed.
#[test]
fn winning_matches_c() {
    let ts = 32;
    for (_, &p) in Singles::presets().presets() {
        for seed in 0..3 {
            let desc = rust_desc(p, format!("win {seed}").as_bytes());
            let is_won = |pair: &Pair<Singles>| Singles::status(&pair.rust.cur) == GameStatus::Won;

            let mut clicked = pair(p, &desc, ts).expect("same start");
            let mut moved = pair(p, &desc, ts).expect("same start");
            moved
                .run(&[input((0, 0), 0x20a), input((0, 0), 0x209)])
                .expect("shows the cursor");
            let mut cursor = (0, 0);
            let solution = solution(p, &desc);
            let black = solution.iter().filter(|(_, mark)| *mark == Mark::Black);
            for &(to, _) in black {
                assert!(!is_won(&clicked), "{p:?}");
                let step = input(middle(ts, to), LEFT);
                clicked.run(&[step]).expect("same play");
            }
            assert!(is_won(&clicked), "{p:?}");
            for (to, mark) in solution {
                let mut keys = Vec::new();
                for (from, to, back, forth) in [
                    (cursor.0, to.0, 0x20b, 0x20c),
                    (cursor.1, to.1, 0x209, 0x20a),
                ] {
                    let arrow = if to < from { back } else { forth };
                    keys.extend(vec![input((0, 0), arrow); from.abs_diff(to) as usize]);
                }
                let select = if mark == Mark::Black { 0x20d } else { 0x20e };
                keys.push(input((0, 0), select));
                moved.run(&keys).expect("same keys");
                cursor = to;
            }
            assert!(is_won(&moved), "{p:?}");
            // It stays won.
            let all_white = Step::Execute("E0,0;E1,0;E0,1".to_owned());
            moved.run(&[all_white]).expect("same play");
            assert!(is_won(&moved), "{p:?}");
        }
    }
}

/// From 48 pixels a tile some lines are wider than C's, but the size of the picture, where
/// the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let mut p = Singles::default_params();
    p.w = 4;
    let desc = rust_desc(p, b"large");
    let state = start(p, &desc);
    let text = "B1,1;C2,1;B0,3";
    let mv = Singles::decode_move(&state, text).expect("a move");
    let state = Singles::execute_move(&mut GameCtx::new(), &state, &mv).expect("fits");
    for ts in [48, 49, 64, 96, 144] {
        let mut c = CSession::new(CGame::singles(), &encode(p), &desc, ts);
        assert!(c.execute(text));
        let mut ui = Singles::new_ui(None);
        assert_eq!(Singles::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Singles::new_drawstate(&state);
        Singles::set_size(&mut ds, &p, ts);
        let mut frame = RecordingDrawing::default();
        let mut dr = Drawing::new(&mut frame);
        Singles::redraw(&mut dr, &mut ds, None, &state, 0, &ui, 0.0, 0.0);
        let step = ts as usize / 11;
        for y in (0..ts * (p.h + 2)).step_by(step) {
            for x in (0..ts * (p.w + 2)).step_by(step) {
                for raw in [LEFT, 0x209 + (x + y) % 4, RIGHT, 0x20d, MIDDLE] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Singles::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Singles>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Singles::cursor_location(&ui, &ds, &state, &p);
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
            ((-2..200_i32, -2..200_i32), prop_oneof![key(), Just(LEFT), Just(RIGHT)]),
            0..60,
        ),
        shows_numbers: bool,
    ) {
        let mut c = CMidend::new(CGame::singles(), &seed, true);
        let mut r = Midend::<Singles>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(200, 200, false, 1.0);
        r.size(200, 200, false, 1.0);

        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        let mut values = Vec::new();
        for item in &mut config {
            if let ConfigValue::Bool(value) = &mut item.value {
                *value = shows_numbers;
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
        ["4", "5", "0"],
        ["5", "5", "1"],
        ["3", "7", "1"],
        ["2", "2", "0"],
        ["1", "5", "0"],
        ["5", "1", "0"],
        ["38", "3", "0"],
        ["63", "5", "0"],
        ["5", "99999", "1"],
        [" 5x", "6", "1"],
        ["", "5", "0"],
        ["-1", "5", "0"],
    ] {
        let mut c = CMidend::new(CGame::singles(), b"dialog", true);
        let mut r = Midend::<Singles>::new(b"dialog", true, MidendOptions::default());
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
