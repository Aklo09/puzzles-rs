//! Differential tests: the Rust `filling` module against C's `filling.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: every preset over many seeds, and random sizes, including
//!   grids one square wide, give C's description; mutated descriptions
//!   validate alike.
//! * The solver, on generated puzzles with some clues changed and on
//!   arbitrary clues, which may contradict each other: the same move.
//! * Play: random scripts of clicks, drags, arrow and select keys, digits and
//!   Escape with modifiers, solutions, raw moves (which may change clues) and
//!   junk, on generated and on arbitrary clues, compared step by step by the
//!   shared driver (`common/mod.rs`). Tiles are at most 48 pixels: above that
//!   the port's lines are wider than C's. The port's borders also cover the
//!   line C draws them beside; [`c_borders`] takes that away again.
//! * The picture's size and what clicks select, at larger tile sizes.
//! * Winning by clicks and by the keyboard, with the completion flash.
//! * The Custom dialog through both mid-ends.
//!
//! [`c_can_solve`] leaves out the clues on which an assertion in C's solver
//! fails.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{Pair, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::{Button, ButtonKind, CursorKey};
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::DrawCall;
use puzzles_core::game::{Game, GameCtx, GameError, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;
use puzzles_games::filling::{Filling, Move, Params, State, Ui, solve};

/// C's colour for each of the port's: clues and borders are drawn in the
/// grid's (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 1, 1];

/// Moves the borders off the thin line on the left of a square and at its
/// top. The port covers the line with them, as it has another colour; in C it
/// has the same one, and the borders start beside it.
fn c_borders(calls: &mut [DrawCall]) {
    let mut square = None;
    for call in calls {
        match call {
            DrawCall::Clip { x, y, .. } => square = Some((*x, *y)),
            DrawCall::Unclip => square = None,
            DrawCall::Rect {
                x,
                y,
                w,
                h,
                colour: 1,
            } => {
                let Some((left, top)) = square else { continue };
                if *x == left {
                    (*x, *w) = (*x + 1, *w - 1);
                }
                if *y == top {
                    (*y, *h) = (*y + 1, *h - 1);
                }
            }
            _ => {}
        }
    }
}

/// C's verdict on a description. It writes its message about a wrong character
/// to a static buffer, which only one test at a time may use.
fn c_validate_desc(p: Params, desc: &str) -> Result<(), String> {
    static BUFFER: Mutex<()> = Mutex::new(());
    let _guard = BUFFER.lock().unwrap_or_else(PoisonError::into_inner);
    CGame::filling().validate_desc(&encode(p), desc)
}

fn encode(p: Params) -> String {
    Filling::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> String {
    let new = Filling::new_desc(&p, &mut RandomState::new(seed), true);
    assert_eq!(new.aux, None);
    new.desc
}

fn start(p: Params, desc: &str) -> State {
    Filling::new_game(&mut GameCtx::new(), &p, desc)
}

/// The numbers of a new game, 0 for empty squares.
fn clues(p: Params, desc: &str) -> Vec<u8> {
    let text = Filling::text_format(&start(p, desc)).expect("Filling has a text format");
    text.lines()
        .filter(|line| line.starts_with('|'))
        .flat_map(|line| line.bytes().skip(2).step_by(4))
        .map(|c| c.saturating_sub(b'0'))
        .collect()
}

/// Whether C can try to solve a puzzle. An assertion fails if two ones touch,
/// also when the solver itself puts them there.
fn c_can_solve(p: Params, state: &State) -> bool {
    let numbers = solve(state, &mut SolverLog::quiet()).numbers;
    let (w, n) = (p.w as usize, numbers.len());
    let ones_touch = (0..n).any(|i| {
        let next = |step: usize| numbers.get(i + step) == Some(&1);
        numbers[i] == 1 && ((i % w + 1 < w && next(1)) || next(w))
    });
    !ones_touch
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Filling::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::filling().presets());
    assert_eq!(rust.len(), 3);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs), so what follows
    /// the last one doesn't start with a digit.
    #[test]
    fn params_decode_encode_validate_match(
        s in "([0-9]{0,9}[x +-]){0,3}[0-9]{0,9}([a-z,:#][a-z0-9,:#]?)?",
        full: bool,
    ) {
        let c = CGame::filling();
        let mut p = Filling::default_params();
        Filling::decode_params(&mut p, &s);
        prop_assert_eq!(Filling::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Filling::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in -2..=3_i32,
        h in prop_oneof![-2..=3_i32, 715_827_880..=715_827_885, Just(i32::MAX)],
        full: bool,
    ) {
        for (w, h) in [(w, h), (h, w)] {
            let s = format!("{w}x{h}");
            let mut p = Filling::default_params();
            Filling::decode_params(&mut p, &s);
            let rust = Filling::validate_params(&p, full).map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, CGame::filling().validate_params(&s, full), "{}", s);
        }
    }
}

fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max).prop_map(|(w, h)| Params { w, h })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

/// Eight threads share the seeds, as the largest preset takes a while.
#[test]
fn presets_generate_c_descriptions() {
    let check = |first: usize| {
        for (_, &p) in Filling::presets().presets() {
            for seed in (first..40).step_by(8) {
                let seed = format!("{seed}");
                let c = CGame::filling().new_desc(&encode(p), seed.as_bytes(), true);
                let rust = (rust_desc(p, seed.as_bytes()), None);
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
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(11), seed in seed()) {
        let c = CGame::filling().new_desc(&encode(p), &seed, true);
        prop_assert_eq!((rust_desc(p, &seed), None), c);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in prop_oneof![3 => any_params(9), 1 => (10..=79, 1..=2).prop_map(|(w, h)| Params { w, h })],
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec![
            'a', 'y', 'z', 'A', '`', '{', '~', '0', '1', '4', '9', '/', ':', ';', 'I', ' ', '-',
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
        let rust = Filling::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, c_validate_desc(p, &desc), "{}", desc);
        if valid {
            let state = start(p, &desc);
            let mut c = CSession::new(CGame::filling(), &encode(p), &desc, 32);
            prop_assert_eq!(Filling::text_format(&state), c.text_format(), "{}", desc);
        }
    }
}

/// C can't read back its own puzzles if they are 80 squares wide or more. The
/// port can.
#[test]
fn wide_puzzles_can_be_read() {
    for w in [79, 80, 130, 210, 256] {
        let p = Params { w, h: 1 };
        let (desc, _) = CGame::filling().new_desc(&encode(p), b"wide", true);
        assert_eq!(rust_desc(p, b"wide"), desc);
        assert_eq!(Filling::validate_desc(&p, &desc), Ok(()), "{w}");
        let c = c_validate_desc(p, &desc);
        assert_eq!(c.is_ok(), w < 80, "{w}: {c:?}");
    }
}

fn encode_clues(clues: &[u8]) -> String {
    let char = |&clue| match clue {
        0 => 'a',
        _ => char::from(b'0' + clue),
    };
    clues.iter().map(char).collect()
}

/// A description with arbitrary clues, or a generated one with some clues
/// changed, added or taken away. In a grid with a side above 9, they can be
/// larger than any digit.
fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let n = (p.w * p.h) as usize;
    let largest = p.w.max(p.h).max(3) as u8;
    let clue = move || prop_oneof![1 => Just(0), 1 => 1..=largest];
    let arbitrary = prop::collection::vec(
        prop_oneof![4 => Just(0), 1 => 1..=largest, 2 => 2..=largest.min(5)],
        n,
    )
    .prop_map(|clues| encode_clues(&clues));
    let changes = prop::collection::vec((0..n, clue()), 0..4);
    let changed = (seed(), changes).prop_map(move |(seed, changes)| {
        let mut clues = clues(p, &rust_desc(p, &seed));
        for (square, clue) in changes {
            clues[square] = clue;
        }
        encode_clues(&clues)
    });
    prop_oneof![1 => arbitrary, 2 => changed]
}

proptest! {
    #![proptest_config(ProptestConfig {
        max_global_rejects: 100_000,
        ..ProptestConfig::with_cases(1000)
    })]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(11).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = start(p, &desc);
        prop_assume!(c_can_solve(p, &state));
        let rust = Filling::solve(&state, &state, None)
            .map(|mv| encode_move::<Filling>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::filling(), &encode(p), &desc, 32).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Button codes as the mid-end passes them on. Filling ignores modifiers.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let base = prop_oneof![
        3 => Just(0x200),
        5 => Just(0x203),
        1 => 0x200..=0x208,
        5 => 0x209..=0x20c,
        3 => prop::sample::select(vec![0x20d, 0x20e]),
        6 => 0x30..=0x39_i32,
        1 => prop::sample::select(vec![0x08, 0x1b, 0x61, 0x2f, 0x3a, 0x7f]),
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script for a grid of `w` × `h` squares at `tilesize`.
fn steps(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let Params { w, h } = p;
    let n = w * h;
    let input = (
        -2..tilesize * (w + 1) + 2,
        -2..tilesize * (h + 1) + 2,
        button(),
    )
        .prop_map(|(x, y, button)| Step::Input { x, y, button });
    let join = |squares: Vec<i32>| {
        let squares: Vec<_> = squares.iter().map(ToString::to_string).collect();
        squares.join(",")
    };
    // Several squares at once, for regions of every kind.
    let moves = (prop::collection::vec(0..n, 1..5), 0..=9_i32)
        .prop_map(move |(squares, number)| Step::Execute(format!("{}_{number}", join(squares))));
    // Solutions that needn't be right.
    let filled = prop::collection::vec(prop_oneof![0..=4_u8, 0..=9_u8, 0..=79_u8], n as usize)
        .prop_map(|numbers| {
            let chars = numbers.iter().map(|&number| char::from(b'0' + number));
            Step::Execute(format!("s{}", chars.collect::<String>()))
        });
    let odd = prop::sample::select(vec![
        "", "_", "_3", "0", "0_", "0,_1", ",0_1", "0_10", "0_-1", "0_1_", "0_1,1", "0;0_1", "s",
        "s0", "S0", "0_1 ", "99999_1", "-1_1",
    ])
    .prop_map(|text| Step::Execute(text.to_owned()));
    let step = prop_oneof![
        24 => input,
        1 => Just(Step::Solve),
        8 => moves,
        1 => filled,
        1 => odd,
    ];
    prop::collection::vec(step, 0..60)
}

/// Runs the steps, but for solutions on which C's assertions fail.
fn run(pair: &mut Pair<Filling>, p: Params, steps: &[Step]) -> Result<(), TestCaseError> {
    let solves = c_can_solve(p, &pair.rust.orig);
    for step in steps {
        if solves || !matches!(step, Step::Solve) {
            pair.run(std::slice::from_ref(step))?;
        }
    }
    Ok(())
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Filling>, TestCaseError> {
    let mut pair = Pair::with_c_calls(CGame::filling(), &p, desc, tilesize, C_COLOURS, |calls| {
        c_borders(calls);
    })?;
    // C reads through a null pointer for Space's label without a selection.
    pair.labels = |ui: &Ui, button| {
        ui.has_selection() || button.kind != ButtonKind::Cursor(CursorKey::Select2)
    };
    Ok(pair)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(800))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(3), 4 => any_params(10)],
            // Not 1, where `c_borders` can't tell a square's right edge
            // from its left one.
            2..=48_i32,
        ).prop_flat_map(|(p, ts)| (Just(p), any_desc(p), Just(ts), steps(p, ts))),
    ) {
        run(&mut pair(p, &desc, tilesize)?, p, &steps)?;
    }
}

/// Above 48 pixels a tile the lines are wider than C's, but the size of the
/// picture and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params { w: 5, h: 4 };
    // A grid without clues, so that every square can be selected.
    let desc = "t";
    let state = start(p, desc);
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::filling(), &encode(p), desc, ts);
        let mut ui = Filling::new_ui(None);
        assert_eq!(Filling::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Filling::new_drawstate(&state);
        Filling::set_size(&mut ds, &p, ts);
        for y in (0..ts * 5).step_by(7) {
            for x in (0..ts * 6).step_by(7) {
                for raw in [0x200, i32::from(b'3')] {
                    let button = Button::from_raw(raw).unwrap();
                    let rust = match Filling::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Filling>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                }
            }
        }
    }
}

/// Clicks and digits, and a cursor that selects as it goes: both end with C's
/// flash.
#[test]
fn winning_matches_c() {
    let ts = 32;
    let input = |x: i32, y: i32, button: i32| Step::Input { x, y, button };
    for (_, &p) in Filling::presets().presets() {
        for seed in 0..3 {
            let desc = rust_desc(p, format!("win {seed}").as_bytes());
            let clues = clues(p, &desc);
            let state = start(p, &desc);
            let Ok(Move::Solve(solution)) = Filling::solve(&state, &state, None) else {
                panic!("{p:?}: no solution");
            };
            let empty: Vec<_> = (0..clues.len()).filter(|&i| clues[i] == 0).collect();

            let mut clicked = pair(p, &desc, ts).expect("same start");
            for &i in &empty {
                let (x, y) = (i as i32 % p.w, i as i32 / p.w);
                let (x, y) = (ts * x + ts / 2 + 5, ts * y + ts / 2 + 5);
                let digit = i32::from(b'0' + solution[i]);
                let steps = [input(x, y, 0x200), input(x, y, 0x206), input(0, 0, digit)];
                clicked.run(&steps).expect("same play");
            }
            assert_eq!(Filling::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");

            // One number at a time, selected with Space on a way through
            // every square.
            let mut typed = pair(p, &desc, ts).expect("same start");
            typed.run(&[input(0, 0, 0x20d)]).expect("shows the cursor");
            let mut at = (0, 0);
            for number in 1..=9 {
                let mut any = false;
                for &i in empty.iter().filter(|&&i| solution[i] == number) {
                    let to = (i as i32 % p.w, i as i32 / p.w);
                    let mut keys =
                        vec![if to.0 < at.0 { 0x20b } else { 0x20c }; at.0.abs_diff(to.0) as usize];
                    keys.extend(vec![
                        if to.1 < at.1 { 0x209 } else { 0x20a };
                        at.1.abs_diff(to.1) as usize
                    ]);
                    keys.push(0x20e);
                    let steps: Vec<_> = keys.into_iter().map(|key| input(0, 0, key)).collect();
                    typed.run(&steps).expect("same keys");
                    at = to;
                    any = true;
                }
                if any {
                    typed
                        .run(&[input(0, 0, i32::from(b'0' + number))])
                        .expect("same digit");
                }
            }
            assert_eq!(Filling::status(&typed.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

/// Aux data, which only a save file made by hand could have, is the solution.
#[test]
fn aux_is_used_like_in_c() {
    let p = Params { w: 3, h: 1 };
    let state = start(p, "a2a");
    let mut c = CSession::new(CGame::filling(), &encode(p), "a2a", 32);
    let rust = |aux| {
        Filling::solve(&state, &state, aux)
            .map(|mv| encode_move::<Filling>(&mv))
            .map_err(|e: GameError| e.message().to_owned())
    };
    assert_eq!(rust(Some("s221")), c.solve(Some("s221")));
    assert_eq!(rust(None), c.solve(None));
    // C then fails to execute the move, and its mid-end asserts.
    assert_eq!(rust(Some("s2")), rust(None));
}

// ---------------------------------------------------------------------
// The mid-end

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["8", "10"],
        ["1", "5"],
        ["2", "2"],
        ["1", "1"],
        ["0", "8"],
        ["7", "-1"],
        ["65536", "65536"],
        [" 5x", "+6"],
    ] {
        let mut c = CMidend::new(CGame::filling(), b"dialog", true);
        let mut r = Midend::<Filling>::new(b"dialog", true, MidendOptions::default());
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
