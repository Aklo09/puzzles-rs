//! Differential tests: the Rust `range` module against C's `range.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: every preset over many seeds, and random sizes, including
//!   grids one square wide, give C's description; mutated descriptions
//!   validate alike.
//! * The solver, on generated puzzles with some clues changed and on
//!   arbitrary clues, which may contradict each other: the same move.
//! * Play: random scripts of clicks, arrow and select keys with modifiers,
//!   hints, solutions, raw moves (which may paint over numbers) and junk, on
//!   generated and on arbitrary clues, compared step by step by the shared
//!   driver (`common/mod.rs`). Tiles are at most 48 pixels: above that the
//!   port's lines are wider than C's.
//! * The picture's size and what clicks do, at larger tile sizes.
//! * Winning by clicks and by hints, with the completion flash.
//! * The preferences file and the Custom dialog through both mid-ends.
//!
//! C's solver takes time exponential in the number of squares that it can't
//! deduce, and writes past the end of an array when every square is black.
//! [`c_can_solve`] leaves such positions out.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{Pair, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::range::{Params, Range, State};

/// C's colour for each of the port's: black squares, numbers and dots are
/// drawn in the grid's, the flash in the cursor's, and the cursor doesn't
/// show on black squares (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 1, 1, 1, 3, 1, 2];

/// The most squares C's solver may be left guessing at.
const MAX_GUESSES: usize = 5;

fn encode(p: Params) -> String {
    Range::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> String {
    let new = Range::new_desc(&p, &mut RandomState::new(seed), true);
    assert_eq!(new.aux, None);
    new.desc
}

/// What the text format shows in each square, without padding.
fn contents(state: &State) -> Vec<String> {
    let text = Range::text_format(state).expect("Range has a text format");
    text.lines()
        .filter_map(|line| line.strip_prefix('|')?.strip_suffix('|'))
        .flat_map(|row| row.split('|'))
        .map(|square| square.trim().to_owned())
        .collect()
}

/// Whether C can solve a position in reasonable time without writing past
/// its arrays.
fn c_can_solve(p: Params, state: &State) -> bool {
    let squares = contents(state);
    assert_eq!(squares.len(), p.w as usize * p.h as usize);
    let empty = squares.iter().filter(|s| s.is_empty()).count();
    let black = squares.iter().filter(|s| s.starts_with('#')).count();
    let solution = Range::solve(state, state, None).expect("the solver never fails");
    let left = empty - solution.paints.len();
    // In a grid of one square, a guess blackens it.
    left <= MAX_GUESSES && black < squares.len() && squares.len() > 1
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Range::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::range().presets());
    assert_eq!(rust.len(), 4);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs), so what follows
    /// the last one doesn't start with a digit.
    #[test]
    fn params_decode_encode_validate_match(
        s in "([0-9]{0,9}[x +-]){0,3}[0-9]{0,9}([a-z,:#][a-z0-9,:#]?)?",
        full: bool,
    ) {
        let c = CGame::range();
        let mut p = Range::default_params();
        Range::decode_params(&mut p, &s);
        prop_assert_eq!(Range::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Range::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(w in -3..=130_i32, h in -3..=130_i32, full: bool) {
        for (w, h) in [(w, h), (w % 4, h), (w, h % 4), (w % 4, h % 4), (w, 128 - w), (w, 129 - w)] {
            let s = format!("{w}x{h}");
            let mut p = Range::default_params();
            Range::decode_params(&mut p, &s);
            let rust = Range::validate_params(&p, full).map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, CGame::range().validate_params(&s, full), "{}", s);
        }
    }
}

/// Sizes that have puzzles.
fn good_params(max: i8) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max)
        .prop_map(|(w, h)| Params { w, h })
        .prop_filter("no puzzles", |p| Range::validate_params(p, true).is_ok())
}

/// Any size a description can have.
fn any_params(max: i8) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max).prop_map(|(w, h)| Params { w, h })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Range::presets().presets() {
        for seed in 0..100 {
            let seed = format!("{seed}");
            let c = CGame::range().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = (rust_desc(p, seed.as_bytes()), None);
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn random_params_generate_c_descriptions(p in good_params(12), seed in seed()) {
        let c = CGame::range().new_desc(&encode(p), &seed, true);
        prop_assert_eq!((rust_desc(p, &seed), None), c);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in good_params(9),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec![
            'a', 'y', 'z', 'A', '`', '{', '0', '1', '9', '_', ' ', ',', '-',
        ]),
    ) {
        let mut desc = rust_desc(p, &seed);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Range::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::range().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            let state = Range::new_game(&mut GameCtx::new(), &p, &desc);
            let mut c = CSession::new(CGame::range(), &encode(p), &desc, 32);
            prop_assert_eq!(Range::text_format(&state), c.text_format(), "{}", desc);
        }
    }
}

/// A description with arbitrary clues, or a generated one with some clues
/// changed, added or taken away.
fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let n = p.w as usize * p.h as usize;
    let largest = p.w + p.h - 1;
    let clue = move || prop_oneof![1 => Just(0), 1 => 1..=largest];
    let encode = |clues: Vec<i8>| {
        let mut desc = String::new();
        for clue in clues {
            match clue {
                0 => desc.push('a'),
                _ => {
                    let _ = write!(desc, "_{clue}");
                }
            }
        }
        desc
    };
    let arbitrary = prop::collection::vec(
        prop_oneof![2 => Just(0), 1 => 1..=largest, 1 => 1..=largest.min(5)],
        n,
    )
    .prop_map(encode);
    let changes = prop::collection::vec((0..n, clue()), 0..4);
    let changed = (seed(), changes).prop_map(move |(seed, changes)| {
        if Range::validate_params(&p, true).is_err() {
            return encode(vec![0; n]);
        }
        let state = Range::new_game(&mut GameCtx::new(), &p, &rust_desc(p, &seed));
        let mut clues: Vec<i8> = contents(&state)
            .iter()
            .map(|square| square.parse().unwrap_or(0))
            .collect();
        for (square, clue) in changes {
            clues[square] = clue;
        }
        encode(clues)
    });
    prop_oneof![1 => arbitrary, 3 => changed]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(9).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = Range::new_game(&mut GameCtx::new(), &p, &desc);
        prop_assume!(c_can_solve(p, &state));
        let rust = Range::solve(&state, &state, None)
            .map(|mv| encode_move::<Range>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::range(), &encode(p), &desc, 32).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Button codes as the mid-end passes them on. Shift changes nothing but
/// arrow keys, and other modifiers make a button do nothing.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x2000, 0x2000, 0x1000, 0x4000, 0x0800]);
    let base = prop_oneof![
        5 => prop::sample::select(vec![0x200, 0x202]),
        1 => 0x200..=0x208,
        5 => 0x209..=0x20c,
        3 => prop::sample::select(vec![0x20d, 0x20e]),
        2 => prop::sample::select(b"hHa".map(i32::from).to_vec()),
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script for a grid of `w` × `h` squares at `tilesize`.
fn steps(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let (w, h) = (i32::from(p.w), i32::from(p.h));
    let input = (
        0..tilesize * (w + 1) + 2,
        0..tilesize * (h + 1) + 2,
        button(),
    )
        .prop_map(|(x, y, button)| Step::Input { x, y, button });
    let op = || {
        (prop::sample::select(vec!['B', 'B', 'W', 'E']), 0..h, 0..w)
            .prop_map(|(c, y, x)| format!("{c},{y},{x}"))
    };
    // Many squares at once, for errors of every kind.
    let moves = prop::collection::vec(op(), 0..12).prop_map(|ops| Step::Execute(ops.concat()));
    let odd = (
        prop::sample::select(vec!["", "S", "SS", " "]),
        op(),
        prop::sample::select(vec!["", ";", "S", "B,-1,0", "W,0,99", "E, 1, 0", "W,0"]),
    )
        .prop_map(|(a, b, c)| Step::Execute(format!("{a}{b}{c}")));
    let junk = "[SBWE,0-3 -]{0,8}".prop_map(Step::Execute);
    let step = prop_oneof![
        16 => input,
        1 => Just(Step::Solve),
        5 => moves,
        2 => odd,
        1 => junk,
    ];
    prop::collection::vec(step, 0..50)
}

/// Runs the steps, but for hints and solutions C can't work out.
fn run(pair: &mut Pair<Range>, p: Params, steps: &[Step]) -> Result<(), TestCaseError> {
    for step in steps {
        let solves = match step {
            Step::Solve => c_can_solve(p, &pair.rust.orig),
            Step::Input { button, .. } if [0x68, 0x48].contains(&(button & !0x2000)) => {
                c_can_solve(p, &pair.rust.cur)
            }
            _ => true,
        };
        if solves {
            pair.run(std::slice::from_ref(step))?;
        }
    }
    Ok(())
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Range>, TestCaseError> {
    Pair::with_c_colours(CGame::range(), &p, desc, tilesize, C_COLOURS)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (any_params(8), 1..=48_i32).prop_flat_map(|(p, ts)| {
            (Just(p), any_desc(p), Just(ts), steps(p, ts))
        }),
    ) {
        run(&mut pair(p, &desc, tilesize)?, p, &steps)?;
    }
}

/// Above 48 pixels a tile the lines are wider than C's, but the size of the
/// picture and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params { w: 5, h: 4 };
    let desc = rust_desc(p, b"large");
    let state = Range::new_game(&mut GameCtx::new(), &p, &desc);
    let mut ui = Range::new_ui(None);
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::range(), &encode(p), &desc, ts);
        assert_eq!(Range::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Range::new_drawstate(&state);
        Range::set_size(&mut ds, &p, ts);
        for y in (0..ts * 5).step_by(7) {
            for x in (0..ts * 6).step_by(7) {
                let button = Button::from_raw(0x200).unwrap();
                let rust = match Range::interpret_move(&state, &mut ui, &ds, x, y, button) {
                    MoveResult::Unused => CMoveResult::Unused,
                    MoveResult::NoEffect => CMoveResult::NoEffect,
                    MoveResult::UiUpdate => CMoveResult::UiUpdate,
                    MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Range>(&mv)),
                };
                assert_eq!(rust, c.interpret(x, y, 0x200), "({x}, {y}) at {ts}");
            }
        }
    }
}

/// Clicks that blacken what the solver does, and hints until nothing is
/// left: both end with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 32;
    for (_, &p) in Range::presets().presets() {
        for seed in 0..3 {
            let desc = rust_desc(p, format!("win {seed}").as_bytes());
            let mut clicked = pair(p, &desc, ts).expect("same start");
            let solution = Range::solve(&clicked.rust.orig, &clicked.rust.orig, None).unwrap();
            let clicks: Vec<_> = solution
                .paints
                .iter()
                .map(|paint| Step::Input {
                    x: ts / 2 + ts * paint.square.0 + 5,
                    y: ts / 2 + ts * paint.square.1 + 5,
                    button: match paint.colour {
                        Some(puzzles_games::range::Colour::Black) => 0x200,
                        _ => 0x202,
                    },
                })
                .collect();
            clicked.run(&clicks).expect("same play");
            assert_eq!(Range::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");

            let mut hinted = pair(p, &desc, ts).expect("same start");
            for _ in 0..=clicks.len() {
                let hint = Step::Input {
                    x: 0,
                    y: 0,
                    button: i32::from(b'h'),
                };
                hinted.run(&[hint]).expect("same hints");
            }
            assert_eq!(Range::status(&hinted.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end

/// Both mid-ends with a preferences file: what they save, and what clicks do.
#[test]
fn preferences_match_c() {
    for prefs in [
        "",
        "left-mouse-button=dot\n",
        "left-mouse-button=fill\n",
        "left-mouse-button=x\n",
    ] {
        let mut c = CMidend::new(CGame::range(), b"prefs", true);
        let mut r = Midend::<Range>::new(b"prefs", true, MidendOptions::default());
        let c_load = c.load_prefs(prefs.as_bytes());
        let r_load = r
            .load_prefs(&mut prefs.as_bytes())
            .map_err(|e| e.to_string());
        assert_eq!(r_load, c_load, "{prefs}");
        c.new_game();
        c.size(320, 224, false, 1.0);
        r.new_game();
        r.size(320, 224, false, 1.0);
        let mut saved = Vec::new();
        r.save_prefs(&mut saved).unwrap();
        assert_eq!(saved, c.save_prefs(), "{prefs}");
        for (i, button) in [0x200, 0x202, 0x200, 0x200, 0x202, 0x202, 0x202]
            .into_iter()
            .cycle()
            .take(80)
            .enumerate()
        {
            let i = i as i32;
            let (x, y) = (20 + 32 * (i / 3 % 9), 20 + 32 * (i / 3 / 9));
            r.process_key(x, y, Button::from_raw(button).unwrap());
            c.process_key(x, y, button);
            let mut save = Vec::new();
            r.serialise(&mut save).unwrap();
            assert_eq!(
                String::from_utf8_lossy(&save),
                String::from_utf8_lossy(&c.serialise()),
                "{prefs}"
            );
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut common::CColours::new(&mut frame, C_COLOURS));
            assert_eq!(frame.to_string(), c.force_redraw(), "{prefs}");
        }
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["8", "10"],
        ["1", "5"],
        ["2", "2"],
        ["0", "8"],
        ["7", "-1"],
        ["64", "65"],
        ["260", "5"],
        [" 5x", "+6"],
    ] {
        let mut c = CMidend::new(CGame::range(), b"dialog", true);
        let mut r = Midend::<Range>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let ConfigValue::String(value) = &item.value else {
                panic!("{item:?}");
            };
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
