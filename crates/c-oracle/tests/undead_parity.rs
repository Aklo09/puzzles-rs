//! Differential tests: the Rust `undead` module against C's `undead.c`, built
//! with a stable sort (`csrc/undead_stable.c`).
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random parameters, give C's
//!   description; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with a number changed, and on
//!   arbitrary ones, some with monsters already there: the same move or error.
//! * Play: random scripts of clicks on squares, monsters and numbers, all keys,
//!   parts of the solution, raw moves and junk, on generated and on arbitrary
//!   puzzles, compared step by step by the shared driver (`common/mod.rs`). The
//!   port's own colours are turned back into C's.
//! * Winning by typing, by clicks and by the cursor keys, with the flash.
//! * Draw traces up to 64 pixels a tile. Above, lines are wider than C's; the
//!   size, the cursor's place and what clicks do still match.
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
use puzzles_games::undead::{Difficulty, Monster, Move, Params, State, Step as MoveStep, Undead};

fn encode(p: Params) -> String {
    Undead::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Undead::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Undead::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Undead>, TestCaseError> {
    Pair::with_c_colours(CGame::undead(), &p, desc, tilesize, C_COLOURS)
}

/// C's colour for each of the port's: the outlines, eyes and hair of monsters
/// have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 2, 0, 2];

const DIFFICULTIES: [Difficulty; 3] = [Difficulty::Easy, Difficulty::Normal, Difficulty::Tricky];

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Undead::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::undead().presets());
    assert_eq!(rust.len(), 8);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            "[0-9]{0,9}(x[0-9]{0,9})?(d[a-z]?)?[a-z ,:-]{0,2}",
            "[0-9]{1,2}x[0-9]{1,2}d[ent]",
        ],
        full: bool,
    ) {
        let c = CGame::undead();
        let mut p = Undead::default_params();
        Undead::decode_params(&mut p, &s);
        prop_assert_eq!(Undead::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Undead::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Sizes and difficulties for which puzzles are quickly found.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (
        4..=max,
        4..=max,
        prop::sample::select(DIFFICULTIES.to_vec()),
    )
        .prop_map(|(w, h, difficulty)| Params { w, h, difficulty })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Undead::presets().presets() {
        for seed in 0..if p.w > 5 { 10 } else { 40 } {
            let seed = format!("{seed}");
            let c = CGame::undead().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(6), seed in seed()) {
        let c = CGame::undead().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// The most squares without a monster in a puzzle for the solver, which may try
/// all of them.
const MOST_OPEN: usize = 8;

/// Any small maze, with numbers that monsters in it could give or not.
fn arbitrary_puzzle() -> impl Strategy<Value = (Params, String)> {
    let size = (
        3..=5_i32,
        3..=4_i32,
        prop::sample::select(DIFFICULTIES.to_vec()),
    );
    let square = prop_oneof![
        6 => prop::sample::select(vec!['L', 'R']),
        5 => Just('.'),
        1 => prop::sample::select(vec!['G', 'V', 'Z']),
    ];
    size.prop_flat_map(move |(w, h, difficulty)| {
        (
            Just(Params { w, h, difficulty }),
            prop::collection::vec(square.clone(), (w * h) as usize),
            prop::collection::vec(0..3_usize, 1..20),
            prop::collection::vec(
                prop_oneof![8 => 0..4_i32, 1 => 0..100_i32],
                (2 * (w + h)) as usize,
            ),
        )
    })
    .prop_filter("few enough to try", |(_, squares, ..)| {
        squares.iter().filter(|&&c| c == '.').count() <= MOST_OPEN
    })
    .prop_map(|(p, squares, kinds, clues)| {
        let mut counts = [0; 3];
        let rooms = squares.iter().filter(|c| !"LR".contains(**c)).count();
        for i in 0..rooms {
            counts[kinds[i % kinds.len()]] += 1;
        }
        let mut desc = format!("{},{},{},", counts[0], counts[1], counts[2]);
        for run in squares.chunk_by(|a, b| *a == '.' && *b == '.') {
            desc.push(if run[0] == '.' {
                char::from(b'`' + run.len() as u8)
            } else {
                run[0]
            });
        }
        for clue in clues {
            let _ = write!(desc, ",{clue}");
        }
        (p, desc)
    })
}

/// A generated puzzle, sometimes with a number around it changed.
fn generated_puzzle(max: i32) -> impl Strategy<Value = (Params, String)> {
    let change = prop::option::of((any::<prop::sample::Index>(), 0..=5_u8));
    (any_params(max), seed(), change).prop_map(|(p, seed, change)| {
        let desc = rust_desc(p, &seed).0;
        let mut fields: Vec<String> = desc.split(',').map(str::to_owned).collect();
        if let Some((at, number)) = change {
            let clue = 4 + at.index(fields.len() - 4);
            fields[clue] = number.to_string();
        }
        (p, fields.join(","))
    })
}

fn any_puzzle() -> impl Strategy<Value = (Params, String)> {
    prop_oneof![1 => arbitrary_puzzle(), 1 => generated_puzzle(5)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_puzzle(),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "a", "b", "z", "L", "R", "G", "V", "Z", "0", "1", "9", ",", ",,", ",1", "-1", " ", "A",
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
        let rust = Undead::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::undead().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }

    /// Whatever the player put in the squares, only the puzzle counts.
    #[test]
    fn solver_matches((p, desc) in any_puzzle(), first in 0..3_u8) {
        let original = start(p, &desc);
        let mut c = CSession::new(CGame::undead(), &encode(p), &desc, 32);
        let mut current = original.clone();
        let room = "GVZ".as_bytes()[usize::from(first)];
        let text = format!("{}0", char::from(room));
        if let Ok(mv) = Undead::decode_move(&current, &text)
            && let Some(next) = Undead::execute_move(&mut GameCtx::new(), &current, &mv)
        {
            prop_assert!(c.execute(&text));
            current = next;
        }
        let rust = Undead::solve(&original, &current, None)
            .map(|mv| encode_move::<Undead>(&mv))
            .map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.solve(None), "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// The monsters that the solver finds, with their squares, or none.
fn solution(p: Params, desc: &str) -> Vec<((i32, i32), Monster)> {
    let state = start(p, desc);
    let Ok(Move(steps)) = Undead::solve(&state, &state, None) else {
        return Vec::new();
    };
    let squares = desc.split(',').nth(3).expect("squares");
    let squares = squares.chars().flat_map(|c| match c {
        'a'..='z' => vec![true; c as usize - 'a' as usize + 1],
        'L' | 'R' => vec![false],
        _ => vec![true],
    });
    let rooms = (0..).zip(squares).filter(|&(_, is_room)| is_room);
    let monsters = steps.into_iter().filter_map(|step| match step {
        MoveStep::Place(monster, _) => Some(monster),
        _ => None,
    });
    rooms
        .map(|(at, _): (i32, _)| (at % p.w, at / p.w))
        .zip(monsters)
        .collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The middle of a square, or of a number around the maze.
fn middle(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let margin = ts / 4;
    (
        margin + (x + 1) * ts + ts / 2,
        margin + (y + 2) * ts + ts / 2,
    )
}

/// A point on a monster above the maze, at the usual sizes.
fn above(p: Params, ts: i32, monster: i32) -> (i32, i32) {
    let width = (p.w + 2) * ts;
    let step = (width / 3).min(ts * 5 / 3);
    (ts / 4 + width / 2 + (monster - 1) * step, ts / 4 + ts / 2)
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let letters: Vec<i32> = "gvzGVZ1230eEaAcCmM4x".bytes().map(i32::from).collect();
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
    let (w, h) = (p.w, p.h);
    let mouse = || prop::sample::select(vec![LEFT, LEFT, RIGHT]);
    let square = move || (0..w, 0..h);
    let anywhere = move || (-ts..ts * (w + 3) + 2, -ts..ts * (h + 4) + 2);

    let clicks = (square(), mouse()).prop_map(move |(at, b)| vec![input(middle(ts, at), b)]);
    let around =
        (-1..=w, -1..=h, mouse()).prop_map(move |(x, y, b)| vec![input(middle(ts, (x, y)), b)]);
    let typed = (
        square(),
        mouse(),
        prop::sample::select("gvze12\u{8}".chars().collect::<Vec<_>>()),
    )
        .prop_map(move |(at, b, c)| vec![input(middle(ts, at), b), input((0, 0), c as i32)]);
    let picked = (square(), mouse(), 0..3, 1..3_usize).prop_map(move |(at, b, monster, times)| {
        let pick = [input(middle(ts, at), b), input(above(p, ts, monster), LEFT)];
        vec![pick; times].concat()
    });
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let part = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if solution.is_empty() {
            return Vec::new();
        }
        let first = first.index(solution.len());
        let some = &solution[first..solution.len().min(first + count)];
        let place = |&(at, monster): &((i32, i32), Monster)| {
            let key = b"gvz"[monster as usize];
            [input(middle(ts, at), LEFT), input((0, 0), i32::from(key))]
        };
        some.iter().flat_map(place).collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let raw = (
        prop::sample::select("GVZEgvz".chars().collect::<Vec<_>>()),
        -1..=w * h,
    )
        .prop_map(move |(kind, room)| one(format!("{kind}{room}")));
    let done = (-1..=w + 2, -1..=h + 2).prop_map(move |(x, y)| one(format!("D{x},{y}")));
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;;",
        ";S",
        "SS",
        "S;S",
        "SG0V1",
        "G",
        "G0;",
        "G0;;",
        "G 0",
        "G+0",
        "G0 ",
        "G0x",
        "g0g0",
        "g0v0z0;G0",
        "E0;M",
        "M",
        "MM;",
        "M;E0",
        "D0,1",
        "D 0, 1",
        "D0 ,1",
        "D0,1;D0,1",
        "D1",
        "D0,0",
        "D0,-2147483648",
        "D-2147483648,1",
        "G99999999999",
        "G4294967296",
        "s",
        "X0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        10 => clicks,
        4 => around,
        12 => typed,
        8 => picked,
        20 => press,
        1 => Just(vec![Step::Solve]),
        4 => part,
        6 => raw,
        2 => done,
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
            prop_oneof![1 => 1..=64_i32, 1 => Just(64), 1 => Just(32)],
        )
            .prop_flat_map(|((p, desc), ts)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), steps)
            }),
    ) {
        pair(p, &desc, tilesize)?.run(&steps.concat())?;
    }
}

/// Every way to put a monster in a square ends with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 64;
    for (_, &p) in Undead::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let solution = solution(p, &desc);
            let is_won = |pair: &Pair<Undead>| Undead::status(&pair.rust.cur) == GameStatus::Won;

            let mut typed = pair(p, &desc, ts).expect("same start");
            let mut clicked = pair(p, &desc, ts).expect("same start");
            let mut moved = pair(p, &desc, ts).expect("same start");
            moved
                .run(&[input((0, 0), 0x20a)])
                .expect("shows the cursor");
            let mut cursor = (0, 0);
            for &(to, monster) in &solution {
                let key = i32::from(b"gvz"[monster as usize]);
                let select = input(middle(ts, to), LEFT);
                let steps = [select.clone(), input((0, 0), key)];
                typed.run(&steps).expect("same play");
                let steps = [select, input(above(p, ts, monster as i32), LEFT)];
                clicked.run(&steps).expect("same clicks");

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
            assert!(
                is_won(&typed) && is_won(&clicked) && is_won(&moved),
                "{p:?}"
            );
            // It stays won.
            let (at, _) = solution[0];
            let clear = [input(middle(ts, at), LEFT), input((0, 0), 0x08)];
            typed.run(&clear).expect("same play");
            assert!(is_won(&typed), "{p:?}");
        }
    }
}

/// Above 64 pixels a tile lines are wider than C's, but the size of the
/// picture, where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let mut p = Undead::default_params();
    (p.w, p.h) = (5, 4);
    let (desc, _) = rust_desc(p, b"large");
    let state = start(p, &desc);
    for ts in [65, 96, 129, 200] {
        let mut c = CSession::new(CGame::undead(), &encode(p), &desc, ts);
        let mut ui = Undead::new_ui(None);
        assert_eq!(Undead::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Undead::new_drawstate(&state);
        Undead::set_size(&mut ds, &p, ts);
        // Each time, as the row above the maze is laid out when it is drawn.
        let redraw = |c: &mut CSession, ds: &mut _, ui: &_| {
            let mut frame = RecordingDrawing::default();
            let mut dr = Drawing::new(&mut frame);
            Undead::redraw(&mut dr, ds, None, &state, 0, ui, 0.0, 0.0);
            c.redraw(false, 0, 0.0, 0.0);
        };
        redraw(&mut c, &mut ds, &ui);
        let step = ts as usize / 7;
        for y in (0..ts * (p.h + 4)).step_by(step) {
            for x in (0..ts * (p.w + 3)).step_by(step) {
                for raw in [LEFT, 0x209 + (x + y) % 4, RIGHT, 0x20d, LEFT] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Undead::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Undead>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Undead::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                    redraw(&mut c, &mut ds, &ui);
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
            ((-2..420_i32, -2..480_i32), prop_oneof![key(), Just(LEFT), Just(RIGHT)]),
            0..60,
        ),
        keeps_highlight: bool,
        monsters in 0..2_usize,
        style in 0..3_usize,
    ) {
        let mut c = CMidend::new(CGame::undead(), &seed, true);
        let mut r = Midend::<Undead>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(420, 480, false, 1.0);
        r.size(420, 480, false, 1.0);

        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        let mut values = Vec::new();
        for item in &mut config {
            match (&mut item.value, item.keyword) {
                (ConfigValue::Bool(value), Some("pencil-keep-highlight")) => {
                    *value = keeps_highlight;
                }
                (ConfigValue::Choices { selected, .. }, Some("monsters")) => *selected = monsters,
                (ConfigValue::Choices { selected, .. }, Some("count-style")) => *selected = style,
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
        ["4", "5", "0"],
        ["6", "4", "1"],
        ["5", "5", "2"],
        ["2", "8", "0"],
        ["8", "2", "0"],
        ["7", "8", "0"],
        ["99999", "99999", "1"],
        [" 5x", "4", "1"],
        ["", "-1", "0"],
    ] {
        let mut c = CMidend::new(CGame::undead(), b"dialog", true);
        let mut r = Midend::<Undead>::new(b"dialog", true, MidendOptions::default());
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
