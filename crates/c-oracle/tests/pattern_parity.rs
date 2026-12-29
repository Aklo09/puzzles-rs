//! Differential tests: the Rust `pattern` module against C's `pattern.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes, give C's
//!   description and aux data; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with numbers changed or squares given,
//!   on arbitrary ones and on lines of more than 256 squares: the same move or
//!   error.
//! * Play: random scripts of clicks and drags with a mouse or a stylus, the cursor
//!   keys with modifiers, parts of the solution, raw moves and junk, on generated
//!   and on arbitrary puzzles, compared step by step by the shared driver
//!   (`common/mod.rs`). The port's own colours are turned back into C's.
//! * Winning by clicks and by keys, with the completion flash.
//! * Draw traces up to 48 pixels a tile. Above, lines are wider than C's; the
//!   size, the cursor's place and what clicks do still match.
//! * The Custom dialog, and play, through both mid-ends.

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
use puzzles_games::pattern::{Colour, Move, Params, Pattern, State};

fn encode(p: Params) -> String {
    Pattern::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Pattern::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Pattern::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Pattern>, TestCaseError> {
    Pair::with_c_colours(CGame::pattern(), &p, desc, tilesize, C_COLOURS)
}

/// C's colour for each of the port's: the cursor on white and on black squares
/// has its own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 6, 6];

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Pattern::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::pattern().presets());
    assert_eq!(rust.len(), 5);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9})?[a-z ,:-]{0,2}",
        full: bool,
    ) {
        let c = CGame::pattern();
        let mut p = Pattern::default_params();
        Pattern::decode_params(&mut p, &s);
        prop_assert_eq!(Pattern::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Pattern::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in prop_oneof![-2..=3_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
        h in prop_oneof![-2..=3_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
    ) {
        let s = format!("{w}x{h}");
        let mut p = Pattern::default_params();
        Pattern::decode_params(&mut p, &s);
        let rust = Pattern::validate_params(&p, true).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::pattern().validate_params(&s, true), "{}", s);
    }
}

fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max)
        .prop_filter("two squares", |(w, h)| w * h >= 2)
        .prop_map(|(w, h)| Params { w, h })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Pattern::presets().presets() {
        for seed in 0..if p.w > 20 { 10 } else { 40 } {
            let seed = format!("{seed}");
            let c = CGame::pattern().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn random_sizes_generate_c_descriptions(p in any_params(16), seed in seed()) {
        let c = CGame::pattern().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// The runs of a line, from the gaps before and lengths of some.
fn fitting_runs(len: i32, runs: &[(i32, i32)]) -> Vec<i32> {
    let mut room = len + 1;
    let mut fitting = Vec::new();
    for &(gap, run) in runs {
        room -= gap + run + 1;
        if room < 0 {
            break;
        }
        fitting.push(run);
    }
    fitting
}

/// Any numbers that fit.
fn arbitrary_numbers(p: Params) -> impl Strategy<Value = String> {
    let run = (0..3_i32, prop_oneof![4 => 1..5_i32, 1 => 5..13_i32]);
    let runs = prop::collection::vec(run, 0..8);
    prop::collection::vec(runs, (p.w + p.h) as usize).prop_map(move |lines| {
        let lines = lines.iter().enumerate().map(|(i, runs)| {
            let len = if (i as i32) < p.w { p.h } else { p.w };
            let runs = fitting_runs(len, runs);
            let runs: Vec<String> = runs.iter().map(ToString::to_string).collect();
            runs.join(".")
        });
        lines.collect::<Vec<_>>().join("/")
    })
}

/// A generated puzzle, sometimes with a number changed. That number is one less,
/// so it still fits.
fn altered_numbers(p: Params) -> impl Strategy<Value = String> {
    let change = prop::option::of(any::<prop::sample::Index>());
    (seed(), change).prop_map(move |(seed, change)| {
        let mut desc = rust_desc(p, &seed).0;
        let digits: Vec<usize> = (0..desc.len())
            .filter(|&i| {
                let number = desc[i..].split(['.', '/']).next().expect("some text");
                number.len() == 1 && ("2"..="9").contains(&number)
            })
            .collect();
        if let Some(at) = change
            && !digits.is_empty()
        {
            let at = digits[at.index(digits.len())];
            let number: u8 = desc[at..=at].parse().expect("a digit");
            // Not part of a longer number.
            if at == 0 || !desc.as_bytes()[at - 1].is_ascii_digit() {
                desc.replace_range(at..=at, &(number - 1).to_string());
            }
        }
        desc
    })
}

/// Squares with a colour from the start, for any description.
fn given_squares(p: Params) -> impl Strategy<Value = String> {
    let square = prop_oneof![20 => Just('.'), 1 => Just('#'), 1 => Just('o')];
    prop::collection::vec(square, (p.w * p.h) as usize).prop_map(|squares| {
        let mut out = String::from(",");
        let mut skip = 0_u8;
        for square in squares {
            if square == '.' {
                skip += 1;
                if skip == 25 {
                    out.push('z');
                    skip = 0;
                }
            } else {
                out.push(char::from(if square == '#' { b'A' } else { b'a' } + skip));
                skip = 0;
            }
        }
        if skip > 0 {
            out.push(char::from(b'a' + skip));
        }
        out
    })
}

fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let numbers = prop_oneof![1 => arbitrary_numbers(p), 3 => altered_numbers(p)];
    let given = prop_oneof![2 => Just(String::new()), 1 => given_squares(p)];
    (numbers, given).prop_map(|(numbers, given)| numbers + &given)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in prop_oneof![any_params(4), any_params(12)]
            .prop_flat_map(|p| (Just(p), any_desc(p))),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "1", "0", "9", ".", "..", "/", "//", ",", ",z", ",a", ",A", "a", "Z", "z", "y", " ",
            " 1", "-1", "+1", "x", "[", "`", "{", "999999999", "2147483646",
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
        // What C's `atoi` does with numbers that don't fit into an `int` depends on
        // the platform.
        let fits = |number: &str| number.is_empty() || number.parse::<i32>().is_ok();
        prop_assume!(desc.split(|c: char| !c.is_ascii_digit()).all(fits));
        let rust = Pattern::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::pattern().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 24)?;
        }
    }
}

fn solutions_match(p: Params, desc: &str) -> Result<bool, TestCaseError> {
    let state = start(p, desc);
    let rust = Pattern::solve(&state, &state, None)
        .map(|mv| encode_move::<Pattern>(&mv))
        .map_err(|e| e.message().to_owned());
    let c = CSession::new(CGame::pattern(), &encode(p), desc, 24).solve(None);
    prop_assert_eq!(&rust, &c, "{}:{}", encode(p), desc);
    Ok(rust.is_ok())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(16).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        solutions_match(p, &desc)?;
    }
}

/// C counts places in bytes, which are too small for these. Two lines, so that
/// there is more than one step.
#[test]
fn long_lines_solve_like_in_c() {
    let mut solved = 0;
    for seed in 0..60_u32 {
        let mut rng = RandomState::new(&seed.to_be_bytes());
        let w = 230 + rng.upto(90) as i32;
        let max_run = 2 + rng.upto(60);
        let mut picture = vec![vec![false; w as usize]; 2];
        for row in &mut picture {
            let mut x = rng.upto(3) as usize;
            while x < row.len() {
                let end = (x + 1 + rng.upto(max_run) as usize).min(row.len());
                row[x..end].fill(true);
                x = end + 1 + (rng.upto(8) / 7) as usize;
            }
        }
        let [top, bottom] = &picture[..] else {
            unreachable!()
        };
        let mut lines: Vec<String> = Vec::new();
        for (&a, &b) in top.iter().zip(bottom) {
            lines.push(match (a, b) {
                (true, true) => "2".into(),
                (false, false) => String::new(),
                _ => "1".into(),
            });
        }
        for row in [top, bottom] {
            let runs = row.split(|&black| !black).filter(|run| !run.is_empty());
            let runs: Vec<String> = runs.map(|run| run.len().to_string()).collect();
            lines.push(runs.join("."));
        }
        let ok = solutions_match(Params { w, h: 2 }, &lines.join("/"));
        solved += u32::from(ok.expect("the same solution"));
    }
    assert!((5..60).contains(&solved), "{solved} solved");
}

#[test]
fn aux_is_used_like_in_c() {
    let p = Pattern::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let aux = aux.expect("generated with aux data");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::pattern(), &encode(p), &desc, 24);
    let solve = |aux| {
        Pattern::solve(&state, &state, Some(aux))
            .map(|mv| encode_move::<Pattern>(&mv))
            .map_err(|e| e.message().to_owned())
    };
    assert_eq!(solve(&aux), c.solve(Some(&aux)));
    // C would return it as the move.
    assert_eq!(solve("S10"), c.solve(None));
}

// ---------------------------------------------------------------------
// Play

/// The solver's black squares, or none.
fn black(p: Params, desc: &str) -> Vec<(i32, i32)> {
    colours(p, desc)
        .into_iter()
        .filter(|&(_, colour)| colour == Colour::Black)
        .map(|(at, _)| at)
        .collect()
}

fn colours(p: Params, desc: &str) -> Vec<((i32, i32), Colour)> {
    let state = start(p, desc);
    let Ok(Move::Solve(colours)) = Pattern::solve(&state, &state, None) else {
        return Vec::new();
    };
    let at = |i: usize| (i as i32 % p.w, i as i32 / p.w);
    (colours.into_iter().enumerate())
        .map(|(i, colour)| (at(i), colour))
        .collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The left or top edge of a square in a line of `len`.
fn edge(ts: i32, len: i32, x: i32) -> i32 {
    3 * ts / 4 + ts / 2 + ts * (len / 5 + 2 + x)
}

/// The middle of a square.
fn middle(p: Params, ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    (edge(ts, p.w, x) + ts / 2, edge(ts, p.h, y) + ts / 2)
}

const LEFT: i32 = 0x200;
const MIDDLE: i32 = 0x201;
const RIGHT: i32 = 0x202;
/// From a button's press to its drag and its release.
const DRAG: i32 = 3;
const RELEASE: i32 = 6;
const STYLUS: i32 = 0x0800;
const CTRL: i32 = 0x1000;
const SHIFT: i32 = 0x2000;

fn click(p: Params, ts: i32, square: (i32, i32), button: i32) -> Vec<Step> {
    let at = middle(p, ts, square);
    vec![input(at, button), input(at, button + RELEASE)]
}

fn mouse() -> impl Strategy<Value = i32> {
    prop::sample::select(vec![
        LEFT,
        LEFT,
        RIGHT,
        RIGHT,
        MIDDLE,
        LEFT | STYLUS,
        RIGHT | STYLUS,
        MIDDLE | STYLUS,
    ])
}

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, CTRL, SHIFT, CTRL | SHIFT, 0x4000, STYLUS]);
    let base = prop_oneof![
        12 => 0x209..=0x20c,
        8 => prop::sample::select(vec![0x20d, 0x20e]),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x0d, 0x31, 0x46]),
        // Any part of a drag.
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let colours = colours(p, desc);
    let (w, h) = (p.w, p.h);
    let square = move || (0..w, 0..h);
    let anywhere = move || (-ts..edge(ts, w, w) + 2 * ts, -ts..edge(ts, h, h) + 2 * ts);

    let clicks = (square(), mouse()).prop_map(move |(at, button)| click(p, ts, at, button));
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let drag = (
        square(),
        prop::collection::vec(anywhere(), 0..4),
        mouse(),
        any::<bool>(),
    )
        .prop_map(move |(from, path, button, is_released)| {
            let mut steps = vec![input(middle(p, ts, from), button)];
            steps.extend(path.iter().map(|&at| input(at, button + DRAG)));
            if is_released {
                let at = path.last().copied().unwrap_or(middle(p, ts, from));
                steps.push(input(at, button + RELEASE));
            }
            steps
        });
    let part = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if colours.is_empty() {
            return Vec::new();
        }
        let first = first.index(colours.len());
        let some = &colours[first..colours.len().min(first + count)];
        let button = |colour| if colour == Colour::Black { LEFT } else { RIGHT };
        some.iter()
            .flat_map(|&(at, colour)| click(p, ts, at, button(colour)))
            .collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let raw = (
        prop::sample::select(vec!['F', 'E', 'U']),
        (-1..=w, -1..=h, -1..=w, -1..=h),
    )
        .prop_map(move |(kind, (x, y, w, h))| one(format!("{kind}{x},{y},{w},{h}")));
    let area = (w * h) as usize;
    let solved = prop::collection::vec(prop::sample::select(vec!['0', '1']), area - 1..=area + 1)
        .prop_map(move |bits| one(format!("S{}", bits.into_iter().collect::<String>())));
    let odd = prop::sample::select(vec![
        "",
        "S",
        "F",
        "F0,0,1",
        "F0,0,1,",
        "F0,0,1,1",
        "F0,0,1,1;",
        "F0,0,1,1junk",
        "F 0, 0, 1, 1",
        "F0 ,0,1,1",
        "E+0,0,1,1",
        "U0,0,0,0",
        "f0,0,1,1",
        "X0,0,1,1",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        14 => clicks,
        16 => press,
        12 => drag,
        1 => Just(vec![Step::Solve]),
        8 => part,
        6 => raw,
        1 => solved,
        2 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(4), 3 => any_params(12)],
            prop_oneof![1 => 1..=48_i32, 1 => Just(24)],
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
    let ts = 24;
    for (_, &p) in Pattern::presets().presets().take(3) {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let white: String = format!("E0,0,{},{}", p.w, p.h);
            let mut clicked = pair(p, &desc, ts).expect("same start");
            let mut typed = pair(p, &desc, ts).expect("same start");
            clicked
                .run(&[Step::Execute(white.clone())])
                .expect("same play");
            typed
                .run(&[Step::Execute(white), input((0, 0), 0x20d)])
                .expect("shows the cursor");
            let mut cursor = (0, 0);
            for square in black(p, &desc) {
                clicked.run(&click(p, ts, square, LEFT)).expect("same play");
                let mut keys = Vec::new();
                for (from, to, back, forth) in [
                    (cursor.0, square.0, 0x20b, 0x20c),
                    (cursor.1, square.1, 0x209, 0x20a),
                ] {
                    let key = if to < from { back } else { forth };
                    keys.extend(vec![input((0, 0), key); from.abs_diff(to) as usize]);
                }
                // From white to black with the second key.
                keys.push(input((0, 0), 0x20e));
                typed.run(&keys).expect("same keys");
                cursor = square;
            }
            assert_eq!(Pattern::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");
            assert_eq!(Pattern::status(&typed.rust.cur), GameStatus::Won, "{p:?}");
            // It stays won.
            clicked
                .run(&click(p, ts, (0, 0), MIDDLE))
                .expect("same play");
            assert_eq!(Pattern::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

/// Above 48 pixels a tile lines are wider than C's, but the size of the
/// picture, where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params { w: 5, h: 4 };
    let (desc, _) = rust_desc(p, b"large");
    let state = start(p, &desc);
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::pattern(), &encode(p), &desc, ts);
        let mut ui = Pattern::new_ui(None);
        assert_eq!(Pattern::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Pattern::new_drawstate(&state);
        Pattern::set_size(&mut ds, &p, ts);
        let (w, h) = c.size(ts);
        let step = ts as usize / 5;
        for y in (0..h).step_by(step) {
            for x in (0..w).step_by(step) {
                // Drags from here to the middle, back, and an arrow key.
                let centre = middle(p, ts, (2, 2));
                for ((x, y), raw) in [
                    ((x, y), LEFT),
                    ((x, y), LEFT + RELEASE),
                    ((x, y), MIDDLE),
                    (centre, MIDDLE + DRAG),
                    (centre, MIDDLE + RELEASE),
                    (centre, RIGHT),
                    ((x, y), RIGHT + DRAG),
                    ((x, y), RIGHT + RELEASE),
                    ((0, 0), 0x209 + (x + y) % 4),
                ] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Pattern::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Pattern>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Pattern::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            ((-2..532_i32, -2..532_i32), prop_oneof![key(), mouse()]),
            0..60,
        ),
    ) {
        let mut c = CMidend::new(CGame::pattern(), &seed, true);
        let mut r = Midend::<Pattern>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(528, 528, false, 1.0);
        r.size(528, 528, false, 1.0);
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
        ["15", "15"],
        ["10", "6"],
        ["1", "1"],
        ["1", "2"],
        ["0", "8"],
        ["99999", "99999"],
        [" 5x", "7"],
        ["", "-1"],
    ] {
        let mut c = CMidend::new(CGame::pattern(), b"dialog", true);
        let mut r = Midend::<Pattern>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let _ = writeln!(
                text,
                "{}|-|string|{}",
                item.name,
                item.as_str().expect("text")
            );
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
