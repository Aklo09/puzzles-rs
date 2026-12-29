//! Differential tests: the Rust `tracks` module against C's `tracks.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over several seeds, and random sizes, give C's
//!   description; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with a number or a given square
//!   changed, and on arbitrary ones: the same move or error.
//! * Play: random scripts of clicks and drags, the cursor keys, parts of the
//!   solution, raw moves and junk, on generated and on arbitrary puzzles, compared
//!   step by step by the shared driver (`common/mod.rs`). The port's own colours
//!   are turned back into C's, and the cursor, which it draws above the track, is
//!   put back below.
//! * Winning by clicks and by keys, with the completion flash.
//! * Draw traces up to 48 pixels a tile. Above, the cursor's outline is wider than
//!   C's; the size, the cursor's place and what clicks do still match.
//! * The Custom dialog, and play, through both mid-ends.
//!
//! The scripts leave out what C can't do: letting go of a button before any press
//! in the grid reads memory that C never set, and a track that leaves the grid
//! elsewhere than at A and B fails an assertion or loops forever.

use std::fmt::Write as _;

use crate::common::{CColours, Pair, Step, encode as encode_move};
use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{DrawCall, RecordingDrawing};
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;
use puzzles_games::tracks::{self, Difficulty, Dir, Mark, Outcome, Params, State, Tracks};

fn encode(p: Params) -> String {
    Tracks::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> String {
    let new = Tracks::new_desc(&p, &mut RandomState::new(seed), true);
    assert_eq!(new.aux, None);
    new.desc
}

fn start(p: Params, desc: &str) -> State {
    Tracks::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Tracks>, TestCaseError> {
    Pair::with_c_calls(CGame::tracks(), &p, desc, tilesize, C_COLOURS, |calls| {
        c_calls(calls);
    })
}

/// Moves the cursor's outline, which the port draws last in a square, to where C
/// draws it: below the track, after the two rectangles that begin a square.
fn c_calls(calls: &mut [DrawCall]) {
    let mut start = 0;
    for i in 0..calls.len() {
        match calls[i] {
            DrawCall::Clip { .. } => start = i,
            DrawCall::Polygon { .. } => calls[start + 3..=i].rotate_right(1),
            _ => {}
        }
    }
}

/// C's colour for each of the port's: crosses have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 5, 8, 9];

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Tracks::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::tracks().presets());
    assert_eq!(rust.len(), 12);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9})?(d[ethx]?)?o?[a-z ,:-]{0,2}",
        full: bool,
    ) {
        let c = CGame::tracks();
        let mut p = Tracks::default_params();
        Tracks::decode_params(&mut p, &s);
        prop_assert_eq!(Tracks::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Tracks::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in prop_oneof![-2..=5_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
        h in prop_oneof![-2..=5_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
    ) {
        let s = format!("{w}x{h}");
        let mut p = Tracks::default_params();
        Tracks::decode_params(&mut p, &s);
        let rust = Tracks::validate_params(&p, true).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::tracks().validate_params(&s, true), "{}", s);
    }
}

/// Sizes that have puzzles of the difficulty: small ones are Easy, but for 4x4,
/// which falls back to that.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (4..=max, 4..=max, 0..3_usize, any::<bool>()).prop_map(|(w, h, difficulty, avoid_ones)| {
        let all = [Difficulty::Easy, Difficulty::Tricky, Difficulty::Hard];
        let hardest = match w.min(h) {
            _ if (w, h) == (4, 4) => 2,
            ..=5 => 0,
            6..=7 => 1,
            _ => 2,
        };
        Params {
            w,
            h,
            difficulty: all[difficulty.min(hardest)],
            avoid_ones,
        }
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

fn check_preset(index: usize, seeds: u32) {
    let presets = Tracks::presets();
    let (_, &p) = presets.presets().nth(index).expect("a preset");
    for seed in 0..seeds {
        let seed = format!("{seed}");
        let c = CGame::tracks().new_desc(&encode(p), seed.as_bytes(), true);
        assert_eq!(
            (rust_desc(p, seed.as_bytes()), None),
            c,
            "{} seed {seed}",
            encode(p)
        );
    }
}

#[test]
fn small_presets_generate_c_descriptions() {
    for index in 0..7 {
        check_preset(index, 15);
    }
}

#[test]
fn large_presets_generate_c_descriptions() {
    for index in 7..12 {
        check_preset(index, 4);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    #[test]
    fn random_sizes_generate_c_descriptions(p in any_params(12), seed in seed()) {
        let c = CGame::tracks().new_desc(&encode(p), &seed, true);
        prop_assert_eq!((rust_desc(p, &seed), None), c, "{}", encode(p));
    }
}

const RIGHT_EDGE: u8 = 1;
const UP_EDGE: u8 = 2;
const LEFT_EDGE: u8 = 4;
const DOWN_EDGE: u8 = 8;

/// A puzzle of random given squares and numbers, without edges that leave the
/// grid but at A and B.
fn arbitrary_desc(p: Params) -> impl Strategy<Value = String> {
    let (w, h) = (p.w as usize, p.h as usize);
    let square = prop_oneof![8 => Just(0_u8), 1 => 1..16_u8];
    let numbers = prop::collection::vec(0..5_i32, w + h);
    (
        prop::collection::vec(square, w * h),
        numbers,
        (0..h, 0..w),
        (0..4_u8, 0..4_u8),
    )
        .prop_map(move |(squares, mut numbers, (entrance, exit), ends)| {
            // C divides by the length of the track less one.
            numbers[0] += 2;
            let (first, last) = (entrance * w, (h - 1) * w + exit);
            let mut desc = String::new();
            for (i, dirs) in squares.into_iter().enumerate() {
                let mut dirs = dirs;
                let mut inside = 15;
                for (is_outside, dir) in [
                    (i % w + 1 == w, RIGHT_EDGE),
                    (i < w, UP_EDGE),
                    (i % w == 0 && i != first, LEFT_EDGE),
                    (i + w >= w * h && i != last, DOWN_EDGE),
                ] {
                    if is_outside {
                        inside &= !dir;
                    }
                }
                if i == first && ends.0 > 0 {
                    dirs = LEFT_EDGE | [RIGHT_EDGE, UP_EDGE, DOWN_EDGE][ends.0 as usize - 1];
                } else if i == last && ends.1 > 0 {
                    dirs = DOWN_EDGE | [RIGHT_EDGE, UP_EDGE, LEFT_EDGE][ends.1 as usize - 1];
                }
                dirs &= inside;
                if dirs.count_ones() == 2 {
                    let _ = write!(desc, "{dirs:X}");
                } else {
                    desc.push('a');
                }
            }
            for (line, number) in numbers.into_iter().enumerate() {
                let is_end = line == exit || line == w + entrance;
                let _ = write!(desc, ",{}{number}", if is_end { "S" } else { "" });
            }
            desc
        })
}

/// A generated puzzle, sometimes with a number changed or a given square less.
fn altered_desc(p: Params) -> impl Strategy<Value = String> {
    let change = prop::option::of((any::<bool>(), any::<prop::sample::Index>()));
    (seed(), change).prop_map(move |(seed, change)| {
        let desc = rust_desc(p, &seed);
        let Some((is_number, at)) = change else {
            return desc;
        };
        let (squares, numbers) = desc.split_once(',').expect("numbers");
        if is_number {
            let mut numbers: Vec<String> = numbers.split(',').map(str::to_owned).collect();
            let at = at.index(numbers.len());
            let (end, number) = match numbers[at].strip_prefix('S') {
                Some(number) => ("S", number),
                None => ("", numbers[at].as_str()),
            };
            let number: i32 = number.parse().expect("a number");
            numbers[at] = format!("{end}{}", number + 1);
            format!("{squares},{}", numbers.join(","))
        } else {
            let mut squares = squares.to_owned();
            let is_given = |&at: &usize| !squares.as_bytes()[at].is_ascii_lowercase();
            let given: Vec<usize> = (0..squares.len()).filter(is_given).collect();
            let at = given[at.index(given.len())];
            squares.replace_range(at..=at, "a");
            format!("{squares},{numbers}")
        }
    })
}

fn any_desc(p: Params) -> impl Strategy<Value = String> {
    prop_oneof![1 => arbitrary_desc(p), 2 => altered_desc(p)]
}

/// Quick to generate.
fn easy(p: Params) -> Params {
    Params {
        difficulty: Difficulty::Easy,
        ..p
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_params(7).prop_flat_map(|p| (Just(p), any_desc(easy(p)))),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "1", "0", "9", "3", "7", "A", "B", "C", "D", "E", "F", "G", "a", "z", "zz", ",", "S",
            "SS", ",S", ",S1", "/", " ", "-1", "123", "`", "{",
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
        let rust = Tracks::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        // C's text has characters for numbers up to 71.
        let is_large = |number: &str| number.trim_start_matches('S').parse().is_ok_and(|n: u64| n > 71);
        let valid = rust.is_ok() && !desc.split(',').skip(1).any(is_large);
        prop_assert_eq!(rust, CGame::tracks().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 33)?;
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(10).prop_flat_map(|p| {
            (Just(p), prop_oneof![1 => any_desc(p), 3 => any_desc(easy(p))])
        }),
    ) {
        let state = start(p, &desc);
        let rust = Tracks::solve(&state, &state, None)
            .map(|mv| encode_move::<Tracks>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::tracks(), &encode(p), &desc, 33).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// The steps of the solution that lay a track, or none.
fn track(p: Params, desc: &str) -> Vec<((i32, i32), Option<Dir>)> {
    let state = start(p, desc);
    let solution = tracks::solve(&state, Difficulty::Hard, &mut SolverLog::quiet());
    if solution.outcome != Outcome::Solved {
        return Vec::new();
    }
    let mv = Tracks::solve(&state, &state, None).expect("solved");
    mv.0.into_iter()
        .filter_map(|step| match step {
            tracks::Step::Mark {
                mark: Mark::Track,
                edge,
                at,
                ..
            } => Some((at, edge)),
            _ => None,
        })
        .collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The left or top edge of a column or row.
fn edge(ts: i32, x: i32) -> i32 {
    let tile = ts / 6 * 6;
    let border = if tile / 8 <= 5 {
        (ts % 6).min(tile / 8)
    } else {
        tile / 8
    };
    (x + 1) * tile + border
}

/// The middle of a square, or next to one of its edges.
fn point(ts: i32, (x, y): (i32, i32), dir: Option<Dir>) -> (i32, i32) {
    let tile = ts / 6 * 6;
    let far = tile / 2 - 2;
    let (dx, dy) = match dir {
        None => (0, 0),
        Some(Dir::Right) => (far, 0),
        Some(Dir::Up) => (0, -far),
        Some(Dir::Left) => (-far, 0),
        Some(Dir::Down) => (0, far),
    };
    (edge(ts, x) + tile / 2 + dx, edge(ts, y) + tile / 2 + dy)
}

const LEFT: i32 = 0x200;
const MIDDLE: i32 = 0x201;
const RIGHT: i32 = 0x202;
/// From a button's press to its drag and its release.
const DRAG: i32 = 3;
const RELEASE: i32 = 6;

fn click(at: (i32, i32), button: i32) -> Vec<Step> {
    vec![input(at, button), input(at, button + RELEASE)]
}

fn mouse() -> impl Strategy<Value = i32> {
    prop::sample::select(vec![LEFT, LEFT, LEFT, RIGHT, RIGHT, MIDDLE])
}

fn key() -> impl Strategy<Value = i32> {
    let base = prop_oneof![
        14 => 0x209..=0x20c,
        10 => prop::sample::select(vec![0x20d, 0x20e]),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x0d, 0x31, 0x46]),
        // Any part of a drag.
        3 => 0x200..=0x208,
    ];
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0, 0x0800, 0x1000, 0x2000, 0x4000]);
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let track = track(p, desc);
    let (w, h) = (p.w, p.h);
    let square = move || (0..w, 0..h);
    let anywhere = move || (-ts..edge(ts, w) + 2 * ts, -ts..edge(ts, h) + 2 * ts);
    let dir = || prop::sample::select(vec![Dir::Right, Dir::Up, Dir::Left, Dir::Down]);

    let clicks = (square(), prop::option::weighted(0.7, dir()), mouse())
        .prop_map(move |(at, dir, button)| click(point(ts, at, dir), button));
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let keys = prop::collection::vec(key(), 1..8)
        .prop_map(|keys| keys.into_iter().map(|key| input((0, 0), key)).collect());
    let drag = (
        prop_oneof![5 => square(), 1 => (-1..=w, -1..=h)],
        prop::collection::vec((any::<bool>(), -1..=w.max(h), -1..=1_i32), 0..4),
        mouse(),
        any::<bool>(),
    )
        .prop_map(move |(from, path, button, is_released)| {
            let mut steps = vec![input(point(ts, from, None), button)];
            let mut at = from;
            for (is_row, to, off) in path {
                at = if is_row {
                    (to, from.1 + off)
                } else {
                    (from.0 + off, to)
                };
                steps.push(input(point(ts, at, None), button + DRAG));
            }
            if is_released {
                steps.push(input(point(ts, at, None), button + RELEASE));
            }
            steps
        });
    let part = (any::<prop::sample::Index>(), 1..14_usize).prop_map(move |(first, count)| {
        if track.is_empty() {
            return Vec::new();
        }
        let first = first.index(track.len());
        let some = &track[first..track.len().min(first + count)];
        some.iter()
            .flat_map(|&(at, dir)| click(point(ts, at, dir), LEFT))
            .collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    // No edges that leave the grid after `S`.
    let raw_step = (
        prop::sample::select(vec!['T', 't', 'N', 'n']),
        prop::sample::select(vec!['S', 'S', 'R', 'U', 'L', 'D']),
        1..w - 1,
        1..h - 1,
    )
        .prop_map(|(kind, edge, x, y)| format!("{kind}{edge}{x},{y}"));
    let raw = (
        prop::sample::select(vec!["", "S;", "S;"]),
        prop::collection::vec(raw_step, 1..5),
        prop::sample::select(vec!["", "", ";", ";S", ";H", ";;"]),
    )
        .prop_map(move |(start, steps, end)| one(format!("{start}{}{end}", steps.join(";"))));
    let odd = prop::sample::select(vec![
        "", ";", "S", "H", "S;", "SS", "S;S", "T", "TS", "TS1", "TS1,", "TS 1, 2", "TS+1,2",
        "TS1 ,2", "TS1,2x", "TX1,2", "TR-1,0", "TL0,0", "TU0,0", "TS99,0", "NS0,99", "nS1,1",
        "tS1,1", "X", "s",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        16 => clicks,
        8 => press,
        12 => keys,
        10 => drag,
        1 => Just(vec![Step::Solve]),
        8 => part,
        4 => raw,
        2 => odd,
    ];
    // C's click position isn't set until the first one.
    let first =
        (square(), mouse()).prop_map(move |(at, button)| vec![input(point(ts, at, None), button)]);
    (first, prop::collection::vec(step, 0..40)).prop_map(|(first, mut steps)| {
        steps.insert(0, first);
        steps
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1200))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            any_params(9),
            prop_oneof![1 => 8..=53_i32, 1 => Just(33)],
        )
            .prop_flat_map(|(p, ts)| (Just(p), any_desc(easy(p)), Just(ts)))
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
    let ts = 33;
    for (_, &p) in Tracks::presets().presets().take(5) {
        for seed in 0..3 {
            let desc = rust_desc(p, format!("win {seed}").as_bytes());
            let mut clicked = pair(p, &desc, ts).expect("same start");
            let mut typed = pair(p, &desc, ts).expect("same start");
            typed
                .run(&[input((0, 0), 0x209)])
                .expect("shows the cursor");
            let mut cursor = (1, 1);
            // Every edge once, from its left or upper square.
            for (at, dir) in track(p, &desc) {
                let half = match dir {
                    Some(Dir::Right) => (1, 0),
                    Some(Dir::Down) => (0, 1),
                    _ => continue,
                };
                clicked
                    .run(&click(point(ts, at, dir), LEFT))
                    .expect("same play");
                // Through the middle of the square, where every move is one half.
                let middle = (2 * at.0 + 1, 2 * at.1 + 1);
                let mut keys = Vec::new();
                let mut go = |from: i32, to: i32, back: i32, forth: i32| {
                    let key = if to < from { back } else { forth };
                    keys.extend(vec![input((0, 0), key); from.abs_diff(to) as usize]);
                };
                go(cursor.0, middle.0, 0x20b, 0x20c);
                go(cursor.1, middle.1, 0x209, 0x20a);
                go(middle.0, middle.0 + half.0, 0x20b, 0x20c);
                go(middle.1, middle.1 + half.1, 0x209, 0x20a);
                keys.push(input((0, 0), 0x20d));
                // Back to the middle.
                keys.push(input((0, 0), if half.0 == 1 { 0x20b } else { 0x209 }));
                typed.run(&keys).expect("same keys");
                cursor = middle;
            }
            assert_eq!(Tracks::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");
            assert_eq!(Tracks::status(&typed.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

/// Above 48 pixels a tile the cursor's outline is wider than C's, but the size
/// of the picture, where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params {
        w: 5,
        h: 4,
        ..easy(Tracks::default_params())
    };
    let desc = rust_desc(p, b"large");
    let state = start(p, &desc);
    for ts in [54, 64, 97, 200] {
        let mut c = CSession::new(CGame::tracks(), &encode(p), &desc, ts);
        let mut ui = Tracks::new_ui(None);
        assert_eq!(Tracks::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Tracks::new_drawstate(&state);
        Tracks::set_size(&mut ds, &p, ts);
        let (w, h) = c.size(ts);
        let step = ts as usize / 7;
        let middle = point(ts, (2, 2), None);
        let mut inputs = vec![(middle, LEFT)];
        for y in (0..h).step_by(step) {
            for x in (0..w).step_by(step) {
                inputs.extend([
                    ((x, y), LEFT),
                    ((x, y), LEFT + RELEASE),
                    ((x, y), RIGHT),
                    ((x, y), RIGHT + RELEASE),
                    (middle, LEFT),
                    ((x, y), LEFT + DRAG),
                    ((x, y), LEFT + RELEASE),
                    ((0, 0), 0x209 + (x + y) % 4),
                    ((0, 0), 0x209 + (x + y) % 3),
                    ((0, 0), 0x20d + x % 2),
                ]);
            }
        }
        for ((x, y), raw) in inputs {
            let button = Button::from_raw(raw).expect("a button");
            let rust = match Tracks::interpret_move(&state, &mut ui, &ds, x, y, button) {
                MoveResult::Unused => CMoveResult::Unused,
                MoveResult::NoEffect => CMoveResult::NoEffect,
                MoveResult::UiUpdate => CMoveResult::UiUpdate,
                MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Tracks>(&mv)),
            };
            assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
            let cursor = Tracks::cursor_location(&ui, &ds, &state, &p);
            assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
        }
    }
}

/// A track that doesn't begin at A wins, but C would never return.
#[test]
fn odd_tracks_end() {
    let small = Params {
        w: 4,
        h: 4,
        ..Tracks::default_params()
    };
    // Down the first column, from the top edge to the bottom one.
    let state = start(small, "AcAcAcAc,S4,0,0,0,1,1,S1,1");
    let mv = Tracks::decode_move(&state, "").expect("no steps");
    let next = Tracks::execute_move(&mut GameCtx::new(), &state, &mv).expect("allowed");
    assert_eq!(Tracks::status(&next), GameStatus::Won);
    // No track at all, with A and B at the same square.
    let state = start(small, "p,S0,0,0,0,0,0,0,S0");
    let next = Tracks::execute_move(&mut GameCtx::new(), &state, &mv).expect("allowed");
    assert_eq!(Tracks::status(&next), GameStatus::Won);
}

// ---------------------------------------------------------------------
// The mid-end

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            ((-2..340_i32, -2..340_i32), prop_oneof![key(), mouse()]),
            0..60,
        ),
    ) {
        let mut c = CMidend::new(CGame::tracks(), &seed, true);
        let mut r = Midend::<Tracks>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(330, 330, false, 1.0);
        r.size(330, 330, false, 1.0);
        for ((x, y), button) in std::iter::once(((160, 160), LEFT)).chain(steps) {
            r.process_key(x, y, Button::from_raw(button).expect("a button"));
            c.process_key(x, y, button);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            c_calls(&mut frame.calls);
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
        ["8", "8", "1", "1"],
        ["10", "6", "0", "0"],
        ["4", "4", "2", "1"],
        ["3", "8", "0", "1"],
        ["0", "8", "0", "1"],
        ["99999", "99999", "1", "0"],
        [" 5x", "7", "0", "1"],
        ["", "-1", "0", "1"],
    ] {
        let mut c = CMidend::new(CGame::tracks(), b"dialog", true);
        let mut r = Midend::<Tracks>::new(b"dialog", true, MidendOptions::default());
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
                ConfigValue::String(text) => v.clone_into(text),
                ConfigValue::Choices { selected, .. } => *selected = v.parse().expect("a number"),
                ConfigValue::Bool(on) => *on = v == "1",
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
