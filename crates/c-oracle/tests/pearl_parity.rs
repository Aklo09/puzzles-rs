//! Differential tests: the Rust `pearl` module against C's `pearl.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary strings.
//! * Generation: every preset over many seeds, some larger sizes, and random parameters,
//!   give C's description and solution; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with clues changed, and on arbitrary clues: the
//!   same move or error from Solve, and the same lines from a hint, also for puzzles that
//!   it can't finish.
//! * Play: random scripts of clicks, drags, all keys, parts of the solution, raw moves and
//!   junk, on generated and on arbitrary puzzles in both styles, compared step by step by
//!   the shared driver (`common/mod.rs`).
//! * Draw traces up to 48 pixels a tile. Above that, some lines are wider than C's; the
//!   size, the cursor's place and what clicks do still match.
//! * Winning by clicks, by one drag around the whole loop, and with the keyboard.
//! * The Custom dialog, the preference, and play, through both mid-ends.
//!
//! C keeps a drag in a list with room for as many squares as the grid has. Fast drags can
//! pass a square twice, so the scripts here end them before the list is full.

use std::fmt::Write as _;

use crate::common::{CColours, Pair, Step, encode as encode_move};
use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::pearl::{Difficulty, Params, Pearl, State};

/// C's colour for each of the port's: black circles, outlines and crosses have their own
/// (also in `theme_parity.rs`). C never uses 1.
const C_COLOURS: &[usize] = &[0, 2, 3, 4, 5, 6, 7, 8, 9, 3, 3, 3, 3];

fn encode(p: Params) -> String {
    Pearl::encode_params(&p, true)
}

fn decode(s: &str) -> Params {
    let mut p = Pearl::default_params();
    Pearl::decode_params(&mut p, s);
    p
}

/// The description and the solution.
fn rust_desc(p: Params, seed: &[u8]) -> (String, String) {
    let new = Pearl::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux.expect("a solution"))
}

fn c_desc(params: &str, seed: &[u8]) -> (String, String) {
    let (desc, aux) = CGame::pearl().new_desc(params, seed, true);
    (desc, aux.expect("a solution"))
}

fn start(p: Params, desc: &str) -> State {
    Pearl::new_game(&mut GameCtx::new(), &p, desc)
}

/// Both games, in the "Loopy-style" or not.
fn pair(p: Params, desc: &str, ts: i32, is_loopy: bool) -> Result<Pair<Pearl>, TestCaseError> {
    let mut pair = Pair::with_c_colours(CGame::pearl(), &p, desc, ts, C_COLOURS)?;
    if is_loopy {
        let mut prefs = Pearl::prefs(&pair.rust.ui);
        choose(&mut prefs[0], 1);
        Pearl::set_prefs(&mut pair.rust.ui, &prefs);
        pair.rust.ds = Pearl::new_drawstate(&pair.rust.cur);
        Pearl::set_size(&mut pair.rust.ds, &p, ts);
        pair.c.choose(0, 1, ts);
        prop_assert_eq!(Pearl::compute_size(&p, ts, &pair.rust.ui), pair.c.size(ts));
    }
    Ok(pair)
}

fn choose(item: &mut ConfigItem, choice: usize) {
    if let ConfigValue::Choices { selected, .. } = &mut item.value {
        *selected = choice;
    }
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Pearl::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::pearl().presets());
    assert_eq!(rust.len(), 8);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            "[0-9]{0,9}(x[0-9]{0,9})?(d[a-z]?)?n?[a-z ,:-]{0,2}",
            "[0-9]{1,2}(x[0-9]{1,2})?(d[et])?n?",
            "[4-6](x[4-6])?d[et]n?",
        ],
        full: bool,
    ) {
        let c = CGame::pearl();
        let p = decode(&s);
        prop_assert_eq!(Pearl::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Pearl::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

fn any_params(most: i32) -> impl Strategy<Value = Params> {
    let difficulty = prop::sample::select(vec![Difficulty::Easy, Difficulty::Tricky]);
    (5..=most, 5..=most, difficulty, prop::bool::weighted(0.2))
        .prop_map(|(w, h, difficulty, allows_unsoluble)| Params {
            w,
            h,
            difficulty,
            allows_unsoluble,
        })
        .prop_filter("too small for Tricky", |p| {
            Pearl::validate_params(p, true).is_ok()
        })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

fn check_generated(p: Params, seeds: std::ops::Range<i32>) {
    for seed in seeds {
        let seed = seed.to_string();
        let c = c_desc(&encode(p), seed.as_bytes());
        assert_eq!(rust_desc(p, seed.as_bytes()), c, "{}#{seed}", encode(p));
    }
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Pearl::presets().presets() {
        check_generated(p, 0..12);
    }
}

#[test]
fn large_sizes_generate_c_descriptions() {
    for id in [
        "5x5de", "5x14de", "15x6dt", "11x11de", "25x25den", "7x40dtn",
    ] {
        check_generated(decode(id), 0..2);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(100))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(8), seed in seed()) {
        prop_assert_eq!(rust_desc(p, &seed), c_desc(&encode(p), &seed), "{}", encode(p));
    }
}

/// Any clues, a few or many.
fn arbitrary_puzzle() -> impl Strategy<Value = (Params, String)> {
    (any_params(7), 0.0..0.5_f64).prop_flat_map(|(p, share)| {
        let clue = prop::option::weighted(share, prop::sample::select(vec!['B', 'W']));
        let clues = prop::collection::vec(clue, (p.w * p.h) as usize);
        (Just(p), clues.prop_map(|clues| write_desc(&clues)))
    })
}

fn write_desc(clues: &[Option<char>]) -> String {
    let mut desc = String::new();
    for run in clues.chunk_by(|a, b| a.is_none() && b.is_none()) {
        match run[0] {
            Some(clue) => desc.push(clue),
            None => desc.extend(run.chunks(26).map(|part| (b'`' + part.len() as u8) as char)),
        }
    }
    desc
}

/// A generated puzzle, sometimes with a clue swapped for the other or for none.
fn generated_puzzle(most: i32) -> impl Strategy<Value = (Params, String)> {
    let change = prop::option::weighted(0.3, any::<(prop::sample::Index, bool)>());
    (any_params(most), seed(), change).prop_map(|(p, seed, change)| {
        let mut desc = rust_desc(p, &seed).0;
        if let Some((at, is_none)) = change {
            let clues: Vec<_> = desc.match_indices(['B', 'W']).map(|(at, _)| at).collect();
            if !clues.is_empty() {
                let at = clues[at.index(clues.len())];
                let new = match &desc[at..=at] {
                    _ if is_none => "a",
                    "B" => "W",
                    _ => "B",
                };
                desc.replace_range(at..=at, new);
            }
        }
        (p, desc)
    })
}

fn any_puzzle() -> impl Strategy<Value = (Params, String)> {
    prop_oneof![1 => arbitrary_puzzle(), 2 => generated_puzzle(7)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_puzzle(),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "a", "b", "z", "B", "W", "BW", "A", "w", " ", "0", "zz", "`", "{", "-",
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
        let rust = Pearl::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::pearl().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 31, false)?;
        }
    }

    /// Hints keep the lines that are there, unless the solver knows better.
    #[test]
    fn solver_matches(
        (p, desc) in any_puzzle(),
        lines in prop::collection::vec(
            (any::<prop::sample::Index>(), any::<bool>()),
            0..8,
        ),
        is_mark: bool,
    ) {
        let mut pair = pair(p, &desc, 31, false)?;
        let kind = if is_mark { 'M' } else { 'F' };
        let steps: Vec<_> = lines
            .into_iter()
            .map(|(at, is_right)| {
                let at = at.index((p.w * p.h) as usize) as i32;
                Step::Execute(link(kind, (at % p.w, at / p.w), if is_right { 1 } else { 8 }))
            })
            .collect();
        pair.run(&steps)?;
        pair.run(&[Step::Solve])?;
        pair.run(&steps)?;
        pair.run(&[Step::Execute("H".to_owned()), Step::Solve])?;
    }

    /// Any text as the solution in a save file.
    #[test]
    fn odd_solutions_match(
        (p, desc) in any_puzzle(),
        seed in seed(),
        at in any::<prop::sample::Index>(),
        c in prop::char::range('/', 'H'),
    ) {
        let mut aux = rust_desc(p, &seed).1;
        let at = at.index(aux.len());
        aux.replace_range(at..=at, &c.to_string());
        let state = start(p, &desc);
        let rust = Pearl::solve(&state, &state, Some(&aux))
            .map(|mv| encode_move::<Pearl>(&mv))
            .map_err(|e| e.message().to_owned());
        let mut c = CSession::new(CGame::pearl(), &encode(p), &desc, 31);
        prop_assert_eq!(rust, c.solve(Some(&aux)), "{}", aux);
    }
}

// ---------------------------------------------------------------------
// Play

/// The move for a line or a mark from a square to the next.
fn link(kind: char, (x, y): (i32, i32), dir: i32) -> String {
    let (dx, dy, back) = match dir {
        1 => (1, 0, 4),
        2 => (0, -1, 8),
        4 => (-1, 0, 1),
        _ => (0, 1, 2),
    };
    format!("{kind}{dir},{x},{y};{kind}{back},{},{}", x + dx, y + dy)
}

/// The squares of the loop that solves a puzzle, in order, and the first one again. None
/// if the solver can't finish it.
fn solution(p: Params, desc: &str) -> Vec<(i32, i32)> {
    let state = start(p, desc);
    let Ok(mv) = Pearl::solve(&state, &state, None) else {
        return Vec::new();
    };
    let mut lines = std::collections::BTreeMap::new();
    for part in encode_move::<Pearl>(&mv).split(';').skip(1) {
        let numbers: Vec<i32> = part[1..].split(',').map(|n| n.parse().unwrap()).collect();
        lines.insert((numbers[1], numbers[2]), numbers[0]);
    }
    let Some((&first, _)) = lines.first_key_value() else {
        return Vec::new();
    };
    let (mut path, mut back) = (vec![first], 0);
    loop {
        let at = path[path.len() - 1];
        let dir = [1, 2, 4, 8]
            .into_iter()
            .find(|&d| d != back && lines[&at] & d != 0);
        let (next, new_back) = match dir.expect("a loop") {
            1 => ((at.0 + 1, at.1), 4),
            2 => ((at.0, at.1 - 1), 8),
            4 => ((at.0 - 1, at.1), 1),
            _ => ((at.0, at.1 + 1), 2),
        };
        path.push(next);
        back = new_back;
        if next == first {
            return path;
        }
    }
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The middle of a square, which can be outside the grid.
fn middle(ts: i32, is_loopy: bool, (x, y): (i32, i32)) -> (i32, i32) {
    let tile = (ts - 1) / 2 * 2 + 1;
    let start = tile / if is_loopy { 8 } else { 2 } + tile / 2;
    (start + x * tile, start + y * tile)
}

const LEFT: i32 = 0x200;
const MIDDLE: i32 = 0x201;
const RIGHT: i32 = 0x202;
/// From a button to its drag, and from that to letting go.
const DRAG: i32 = 3;
const RELEASE: i32 = 6;

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x1000, 0x2000, 0x3000, 0x4000]);
    let base = prop_oneof![
        20 => 0x209..=0x20c,
        5 => Just(0x20d),
        1 => Just(0x20e),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x0d, 0x20, 0x31, 0x68, 0x48]),
        // Any button, pressed, dragged or let go.
        1 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// Ends drags before C's list of their squares can be full.
fn limit_drags(p: Params, steps: Vec<Step>) -> Vec<Step> {
    let room = p.w * p.h - 2;
    let mut used = 0;
    let mut limited = Vec::new();
    for step in steps {
        if let Step::Input { button, .. } = step {
            let new = match button & 0x3ff {
                0x200..=0x202 | 0x206..=0x208 => {
                    used = 0;
                    0
                }
                0x203 => p.w.max(p.h) - 1,
                0x209..=0x20c => 1,
                _ => 0,
            };
            if used + new > room {
                limited.push(input((0, 0), LEFT + RELEASE));
                used = 0;
            }
            used += new;
        }
        limited.push(step);
    }
    limited
}

/// A script; groups of steps that belong together.
fn steps(
    p: Params,
    desc: &str,
    ts: i32,
    is_loopy: bool,
) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let solution = solution(p, desc);
    let (w, h) = (p.w, p.h);
    let mouse = || prop::sample::select(vec![LEFT, LEFT, LEFT, LEFT, RIGHT, RIGHT, MIDDLE]);
    let anywhere = move || (-ts..ts * (w + 2) + 2, -ts..ts * (h + 2) + 2);

    let click = (0..w, 0..h, -ts / 2..=ts / 2, -ts / 2..=ts / 2, mouse()).prop_map(
        move |(x, y, dx, dy, b)| {
            let (x, y) = middle(ts, is_loopy, (x, y));
            let at = (x + dx, y + dy);
            vec![input(at, b), input(at, b + RELEASE)]
        },
    );
    // Steps to the next squares, back, and sometimes far.
    let hop = prop_oneof![
        12 => prop::sample::select(vec![(1, 0), (0, 1), (-1, 0), (0, -1)]),
        1 => (-3..=3, -3..=3),
    ];
    let hops = prop::collection::vec(hop, 0..16);
    let drag = (-1..=w, -1..=h, hops, mouse(), 0..10).prop_map(move |(x, y, hops, b, end)| {
        let mut at = (x, y);
        let mut steps = vec![input(middle(ts, is_loopy, at), b)];
        for (dx, dy) in hops {
            at = (at.0 + dx, at.1 + dy);
            steps.push(input(middle(ts, is_loopy, at), b + DRAG));
        }
        match end {
            0 => {}
            1 => steps.push(input((0, 0), 0x1b)),
            _ => steps.push(input(middle(ts, is_loopy, at), b + RELEASE)),
        }
        steps
    });
    let keys = prop::collection::vec(key(), 1..12)
        .prop_map(|keys| keys.into_iter().map(|key| input((0, 0), key)).collect());
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let part = (any::<prop::sample::Index>(), 1..30_usize).prop_map(move |(first, count)| {
        if solution.is_empty() {
            return Vec::new();
        }
        let first = first.index(solution.len() - 1);
        let some = &solution[first..solution.len().min(first + count)];
        let step = |ends: &[(i32, i32)]| {
            let dir = match (ends[1].0 - ends[0].0, ends[1].1 - ends[0].1) {
                (1, _) => 1,
                (_, -1) => 2,
                (-1, _) => 4,
                _ => 8,
            };
            Step::Execute(link('F', ends[0], dir))
        };
        some.windows(2).map(step).collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let change = (
        prop::sample::select(vec!['F', 'F', 'M', 'M', 'L', 'N', 'R']),
        -1..=16_i32,
        -1..=w,
        -1..=h,
    )
        .prop_map(|(kind, dirs, x, y)| format!("{kind}{dirs},{x},{y}"));
    // Mostly with half lines, which are refused.
    let raw = (
        prop::collection::vec(change, 1..4),
        prop::sample::select(vec!["", "", "S;"]),
        prop::sample::select(vec!["", "", ";", ";H"]),
    )
        .prop_map(move |(changes, start, end)| one(format!("{start}{}{end}", changes.join(";"))));
    let whole = (
        prop::sample::select(vec!['F', 'M', 'L', 'N']),
        0..w,
        0..h,
        prop::sample::select(vec![1, 2, 4, 8]),
    )
        .prop_map(move |(kind, x, y, dir)| one(link(kind, (x, y), dir)));
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;S",
        "S;H",
        "SH",
        "H",
        "H;",
        "HH",
        ";",
        ";H",
        "F0,0,0",
        "F0,0,0;;",
        "F 0, 0, 0",
        "F0 ,0,0",
        "F+0,0,0",
        "F0,0",
        "F0,0,",
        "F0,0,0x",
        "f0,0,0",
        "M15,2,2",
        "L4,0,2",
        "L2,2,0",
        "R4,0,2",
        "F4294967296,0,0",
        "X",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        12 => click,
        12 => drag,
        8 => keys,
        8 => press,
        1 => Just(vec![Step::Solve]),
        5 => part,
        4 => raw,
        6 => whole,
        3 => odd,
    ];
    prop::collection::vec(step, 0..25)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, is_loopy, steps) in (
            any_puzzle(),
            prop_oneof![2 => 1..=MOST, 1 => Just(31), 1 => Just(MOST)],
            any::<bool>(),
        )
            .prop_flat_map(|((p, desc), ts, is_loopy)| {
                let steps = steps(p, &desc, ts, is_loopy);
                (Just(p), Just(desc), Just(ts), Just(is_loopy), steps)
            }),
    ) {
        pair(p, &desc, tilesize, is_loopy)?.run(&limit_drags(p, steps.concat()))?;
    }
}

/// The largest tile size at which the port draws the same as C.
const MOST: i32 = 48;

/// From 49 pixels a tile some lines are wider than C's, but the size of the picture, where
/// the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = decode("6x5de");
    let desc = rust_desc(p, b"large").0;
    let state = start(p, &desc);
    let text = "F1,1,1;F4,2,1;M8,3,2;M2,3,3";
    let mv = Pearl::decode_move(&state, text).expect("a move");
    let state = Pearl::execute_move(&mut GameCtx::new(), &state, &mv).expect("fits");
    for (ts, style) in [49, 50, 62, 96, 145]
        .into_iter()
        .flat_map(|ts| [(ts, 0), (ts, 1)])
    {
        let mut c = CSession::new(CGame::pearl(), &encode(p), &desc, ts);
        c.choose(0, style, ts);
        assert!(c.execute(text));
        let mut ui = Pearl::new_ui(None);
        let mut prefs = Pearl::prefs(&ui);
        choose(&mut prefs[0], style as usize);
        Pearl::set_prefs(&mut ui, &prefs);
        assert_eq!(Pearl::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Pearl::new_drawstate(&state);
        Pearl::set_size(&mut ds, &p, ts);
        let step = ts as usize / 11;
        for y in (0..ts * (p.h + 2)).step_by(step) {
            for x in (0..ts * (p.w + 2)).step_by(step) {
                for raw in [
                    LEFT,
                    LEFT + RELEASE,
                    RIGHT,
                    RIGHT + RELEASE,
                    0x20a + (x + y) % 3,
                ] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Pearl::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Pearl>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Pearl::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                }
            }
        }
    }
}

/// The loop drawn line by line, with one drag, and with keys, each with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 31;
    for (_, &p) in Pearl::presets().presets() {
        for seed in 0..3 {
            let is_loopy = seed == 1;
            let desc = rust_desc(p, format!("win {seed}").as_bytes()).0;
            let is_won = |pair: &Pair<Pearl>| Pearl::status(&pair.rust.cur) == GameStatus::Won;
            let new = || pair(p, &desc, ts, is_loopy).expect("same start");
            let path = solution(p, &desc);
            let at = |square| middle(ts, is_loopy, square);

            let mut clicked = new();
            for ends in path.windows(2) {
                assert!(!is_won(&clicked), "{p:?}");
                // Close to the edge between the two.
                let (from, to) = (at(ends[0]), at(ends[1]));
                let edge = ((from.0 * 3 + to.0 * 2) / 5, (from.1 * 3 + to.1 * 2) / 5);
                clicked
                    .run(&[input(edge, LEFT), input(edge, LEFT + RELEASE)])
                    .expect("same play");
            }
            assert!(is_won(&clicked), "{p:?}");
            // It stays won.
            let undraw = |ends: &[(i32, i32)]| {
                let (from, to) = (at(ends[0]), at(ends[1]));
                [
                    input(from, LEFT),
                    input(to, LEFT + DRAG),
                    input(to, LEFT + RELEASE),
                ]
            };
            clicked.run(&undraw(&path[..2])).expect("same play");
            assert!(is_won(&clicked), "{p:?}");

            // C has no room for a loop through all squares.
            if path.len() <= (p.w * p.h) as usize {
                let mut dragged = new();
                let mut steps = vec![input(at(path[0]), LEFT)];
                steps.extend(path[1..].iter().map(|&to| input(at(to), LEFT + DRAG)));
                steps.push(input(at(path[0]), LEFT + RELEASE));
                dragged.run(&steps).expect("same play");
                assert!(is_won(&dragged), "{p:?}");
            }

            // To the first square, then once with a drag and once with Ctrl.
            for ctrl in [0, 0x1000] {
                if ctrl == 0 && path.len() > (p.w * p.h) as usize {
                    continue;
                }
                let mut moved = new();
                let mut keys = vec![0x20c];
                keys.extend(vec![0x20c; path[0].0 as usize]);
                keys.extend(vec![0x20a; path[0].1 as usize]);
                if ctrl == 0 {
                    keys.push(0x20d);
                }
                for ends in path.windows(2) {
                    let arrow = match (ends[1].0 - ends[0].0, ends[1].1 - ends[0].1) {
                        (1, _) => 0x20c,
                        (-1, _) => 0x20b,
                        (_, 1) => 0x20a,
                        _ => 0x209,
                    };
                    keys.push(arrow | ctrl);
                }
                if ctrl == 0 {
                    keys.push(0x20d);
                }
                let steps: Vec<_> = keys.into_iter().map(|key| input((0, 0), key)).collect();
                moved.run(&steps).expect("same keys");
                assert!(is_won(&moved), "{p:?}");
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
            (
                (-2..200_i32, -2..200_i32),
                prop_oneof![2 => key(), 1 => 0x200..=0x208, 1 => Just(LEFT + DRAG)],
            ),
            0..60,
        ),
        is_loopy: bool,
    ) {
        let mut c = CMidend::new(CGame::pearl(), &seed, true);
        let mut r = Midend::<Pearl>::new(&seed, true, MidendOptions::default());
        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        let mut values = Vec::new();
        for item in &mut config {
            choose(item, usize::from(is_loopy));
            values.push(match &item.value {
                ConfigValue::Bool(value) => usize::from(*value).to_string(),
                ConfigValue::Choices { selected, .. } => selected.to_string(),
                ConfigValue::String(_) => unreachable!("no text"),
            });
        }
        r.set_config(ConfigKind::Prefs, &config).expect("accepted");
        let values: Vec<&str> = values.iter().map(String::as_str).collect();
        prop_assert_eq!(c.set_config(PREFS, &values), Ok(()));

        let p = decode("6x6de");
        c.set_params("6x6de");
        r.set_params(&p);
        c.new_game();
        r.new_game();
        prop_assert_eq!(c.size(200, 200, false, 1.0), r.size(200, 200, false, 1.0));

        let steps = steps.into_iter().map(|(at, button)| input(at, button));
        for step in limit_drags(p, steps.collect()) {
            let Step::Input { x, y, button } = step else {
                continue;
            };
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
        prop_assert_eq!(r.solve().map_err(|e| e.message().to_owned()), c.solve());
        let mut save = Vec::new();
        r.serialise(&mut save).expect("written to memory");
        prop_assert_eq!(
            String::from_utf8_lossy(&save).into_owned(),
            String::from_utf8_lossy(&c.serialise()).into_owned()
        );
        let mut prefs = Vec::new();
        r.save_prefs(&mut prefs).expect("written to memory");
        prop_assert_eq!(prefs, c.save_prefs());
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["6", "5", "0", "0"],
        ["6", "5", "1", "0"],
        ["5", "5", "1", "0"],
        ["5", "5", "0", "1"],
        ["20", "20", "1", "1"],
        ["4", "8", "0", "0"],
        ["8", "4", "0", "0"],
        ["99999", "99999", "0", "1"],
        [" 7x", "6", "0", "0"],
        ["", "6", "0", "0"],
        ["-1", "6", "0", "0"],
    ] {
        let mut c = CMidend::new(CGame::pearl(), b"dialog", true);
        let mut r = Midend::<Pearl>::new(b"dialog", true, MidendOptions::default());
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
