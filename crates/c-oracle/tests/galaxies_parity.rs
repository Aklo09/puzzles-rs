//! Differential tests: the Rust `galaxies` module against C's `galaxies.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes, give C's
//!   description and aux data; mutated descriptions validate alike.
//! * The solver, on generated puzzles with dots moved, added and left out, and on
//!   arbitrary ones with dots of both colours: the same move or the same failure.
//! * Play: random scripts of clicks, drags of arrows, the cursor keys with
//!   modifiers, H, parts of the solution, raw moves and junk, on generated and on
//!   arbitrary puzzles, compared step by step by the shared driver
//!   (`common/mod.rs`). The port's own colours are turned back into C's, and its
//!   wider lines are made thin again.
//! * Which edge, dot or square each pixel belongs to, at many tile sizes.
//! * Winning by clicks and by keys, with the completion flash.
//! * The Custom dialog, and play, through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{CColours, Pair, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{DrawCall, RecordingDrawing};
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::galaxies::{Difficulty, Galaxies, Move, Params, Point, State, Step as MoveStep};

fn encode(p: Params) -> String {
    Galaxies::encode_params(&p, true)
}

fn decode(s: &str) -> Params {
    let mut p = Galaxies::default_params();
    Galaxies::decode_params(&mut p, s);
    p
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Galaxies::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Galaxies::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Galaxies>, TestCaseError> {
    let c_calls = move |calls: &mut Vec<DrawCall>| make_thin(tilesize, calls);
    Pair::with_c_calls(CGame::galaxies(), &p, desc, tilesize, C_COLOURS, c_calls)
}

/// C's colour for each of the port's: the outlines of dots, the grid in black
/// regions, and the cursor there and on dots have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 4, 4, 8, 8, 8];
const C_BLACK_DOT: usize = 4;
const C_GRID: usize = 5;
const C_CURSOR: usize = 8;

/// Makes the lines of the port's calls, already in C's colours, as thin as C's:
/// those of the grid, arrows and the cursor, and the outlines of dots.
fn make_thin(ts: i32, calls: &mut Vec<DrawCall>) {
    let thin = (ts + 47) / 48;
    let line = (ts / 16).max(2);
    let mut kept: Vec<DrawCall> = Vec::new();
    let mut rest = &calls[..];
    while let Some((call, after)) = rest.split_first() {
        rest = after;
        kept.push(match *call {
            DrawCall::Rect { x, y, w, h, colour } if [C_GRID, C_BLACK_DOT].contains(&colour) => {
                assert!((w, h) == (thin, ts) || (w, h) == (ts, thin));
                let (w, h) = if (w, h) == (thin, ts) { (1, h) } else { (w, 1) };
                DrawCall::Rect { x, y, w, h, colour }
            }
            DrawCall::ThickLine {
                thickness,
                x1,
                y1,
                x2,
                y2,
                colour,
            } => {
                assert_eq!(thickness.to_bits(), (line as f32).to_bits());
                let [x1, y1, x2, y2] = [x1, y1, x2, y2].map(|x| (x - 0.5) as i32);
                DrawCall::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    colour,
                }
            }
            // The cursor's outline has four sides, and the cursor on an edge is one
            // rectangle.
            DrawCall::Rect {
                x, y, w, colour, ..
            } if colour == C_CURSOR
                && matches!(
                    after,
                    [
                        DrawCall::Rect {
                            colour: C_CURSOR,
                            ..
                        },
                        ..
                    ]
                ) =>
            {
                rest = &after[3..];
                let (right, bottom) = (x + w - 1, y + w - 1);
                DrawCall::Polygon {
                    points: vec![(x, y), (x, bottom), (right, bottom), (right, y)],
                    fill: None,
                    outline: C_CURSOR,
                }
            }
            DrawCall::Circle { cx, cy, radius, .. } if thin > 1 => {
                let Some((
                    DrawCall::Circle {
                        radius: inner,
                        fill,
                        ..
                    },
                    after,
                )) = after.split_first()
                else {
                    panic!("a dot without an inside");
                };
                assert_eq!(*inner, radius - thin);
                rest = after;
                DrawCall::Circle {
                    cx,
                    cy,
                    radius,
                    fill: *fill,
                    outline: C_BLACK_DOT,
                }
            }
            ref other => other.clone(),
        });
    }
    *calls = kept;
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Galaxies::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::galaxies().presets());
    assert_eq!(rust.len(), 6);
}

fn params_match(s: &str, full: bool) -> Result<(), TestCaseError> {
    let c = CGame::galaxies();
    let p = decode(s);
    prop_assert_eq!(
        Galaxies::encode_params(&p, full),
        c.encode_params(s, full),
        "{}",
        s
    );
    let rust = Galaxies::validate_params(&p, full).map_err(|e| e.message().to_owned());
    prop_assert_eq!(rust, c.validate_params(s, full), "{}", s);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9})?(d[nuNUx0]?)?[a-z ,:]{0,2}",
        full: bool,
    ) {
        params_match(&s, full)?;
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in prop_oneof![-2..=5_i32, 23_165..=23_175_i32, i32::MAX / 2 - 2..=i32::MAX / 2 + 2],
        h in prop_oneof![
            -2..=5_i32,
            23_165..=23_175_i32,
            178_956_965..=178_956_975_i32,
            i32::MAX / 2 - 2..=i32::MAX / 2 + 2,
            Just(i32::MAX),
        ],
        is_swapped: bool,
    ) {
        let (w, h) = if is_swapped { (h, w) } else { (w, h) };
        params_match(&format!("{w}x{h}"), true)?;
    }
}

/// Sizes up to `max` for which there are puzzles of the difficulty: generating
/// never ends for the others, in C and here.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    let difficulty = prop::sample::select(vec![Difficulty::Normal, Difficulty::Unreasonable]);
    (3..=max, 3..=max, difficulty).prop_map(|(w, h, difficulty)| Params {
        w,
        h,
        difficulty: if w * h < 20 {
            Difficulty::Normal
        } else {
            difficulty
        },
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Galaxies::presets().presets() {
        let seeds = if p.w <= 10 { 40 } else { 10 };
        for seed in 0..seeds {
            let seed = format!("{seed}");
            let c = CGame::galaxies().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in prop_oneof![any_params(5), any_params(12)],
        seed in seed(),
    ) {
        let c = CGame::galaxies().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// The places of the dots of a valid description, and whether each is black.
fn dots(p: Params, desc: &str) -> Vec<(i32, bool)> {
    let mut at = 0;
    let mut dots = Vec::new();
    for c in desc.bytes() {
        if c == b'z' {
            at += 25;
            continue;
        }
        at += i32::from(c.to_ascii_lowercase() - b'a');
        dots.push((at, c.is_ascii_uppercase()));
        at += 1;
    }
    assert!(at <= (2 * p.w - 1) * (2 * p.h - 1));
    dots
}

/// Writes a description, without dots that are too close to an earlier one.
fn write_dots(p: Params, dots: &[(i32, bool)]) -> String {
    let columns = 2 * p.w - 1;
    // The squares that a dot touches.
    let touched = |at: i32| {
        let (x, y) = (at % columns + 1, at / columns + 1);
        let squares = |x: i32| (x - 1) / 2..=x / 2;
        squares(y).flat_map(move |y| squares(x).map(move |x| (x, y)))
    };
    let mut taken = std::collections::HashSet::new();
    let mut kept = std::collections::BTreeMap::new();
    for &(at, is_black) in dots {
        if touched(at).all(|square| !taken.contains(&square)) {
            taken.extend(touched(at));
            kept.insert(at, is_black);
        }
    }
    let mut desc = String::new();
    let mut next = 0;
    for (at, is_black) in kept {
        let gap = at - next;
        desc += &"z".repeat((gap / 25) as usize);
        let first = if is_black { b'A' } else { b'a' };
        desc.push(char::from(first + (gap % 25) as u8));
        next = at + 1;
    }
    desc
}

/// Dots of both colours anywhere.
fn arbitrary_desc(p: Params) -> impl Strategy<Value = String> {
    let places = (2 * p.w - 1) * (2 * p.h - 1);
    prop::collection::vec((0..places, any::<bool>()), 0..(p.w * p.h) as usize)
        .prop_map(move |dots| write_dots(p, &dots))
}

/// A generated puzzle, sometimes with black dots, and sometimes with a dot moved,
/// added or left out.
fn altered_desc(p: Params) -> impl Strategy<Value = String> {
    let places = (2 * p.w - 1) * (2 * p.h - 1);
    let change = (any::<prop::sample::Index>(), 0..places, 0..6_u8);
    (seed(), any::<u64>(), change).prop_map(move |(seed, black, (index, place, change))| {
        let mut dots = dots(p, &rust_desc(p, &seed).0);
        for (i, dot) in dots.iter_mut().enumerate() {
            dot.1 = black >> (i % 64) & 1 != 0;
        }
        let index = index.index(dots.len());
        match change {
            0 => dots[index].0 = place,
            1 => dots.insert(0, (place, false)),
            2 => {
                dots.remove(index);
            }
            _ => {}
        }
        write_dots(p, &dots)
    })
}

fn any_desc(p: Params) -> impl Strategy<Value = String> {
    prop_oneof![1 => arbitrary_desc(p), 3 => altered_desc(p)]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in prop_oneof![any_params(5), any_params(9)]
            .prop_flat_map(|p| (Just(p), any_desc(p))),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "a", "A", "b", "y", "Y", "z", "Z", "zz", "1", " ", "`", "{", "@", "[", ",", "é",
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
        let rust = Galaxies::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::galaxies().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }

    #[test]
    fn solver_matches(
        (p, desc) in prop_oneof![any_params(5), any_params(7)]
            .prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = start(p, &desc);
        let rust = Galaxies::solve(&state, &state, None)
            .map(|mv| encode_move::<Galaxies>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::galaxies(), &encode(p), &desc, 32).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

#[test]
fn aux_is_used_like_in_c() {
    let p = Galaxies::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let aux = aux.expect("generated with aux data");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::galaxies(), &encode(p), &desc, 32);
    let solve = |aux| {
        Galaxies::solve(&state, &state, Some(aux))
            .map(|mv| encode_move::<Galaxies>(&mv))
            .map_err(|e| e.message().to_owned())
    };
    // Any move will do.
    for aux in [&aux[..], "S", "", "E2,1", "E2,1;E2,3"] {
        assert_eq!(solve(aux), c.solve(Some(aux)), "{aux}");
    }
    // The solver finds the same.
    assert_eq!(solve(&aux), c.solve(None));
    // C reads through a null pointer.
    for aux in ["x", "E0,0", "E2,1;"] {
        let expected = if aux.ends_with(';') { Some(aux) } else { None };
        assert_eq!(solve(aux), c.solve(expected), "{aux}");
    }
}

// ---------------------------------------------------------------------
// Play

/// The edges with a line in the solution, if there is one.
fn solution(p: Params, desc: &str) -> Vec<Point> {
    let state = start(p, desc);
    let Ok(Move(steps)) = Galaxies::solve(&state, &state, None) else {
        return Vec::new();
    };
    let edge = |step| match step {
        MoveStep::ToggleLine(at) => Some(at),
        _ => None,
    };
    steps.into_iter().filter_map(edge).collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The pixel at a point given in halves of a square.
fn pixel(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    (ts + x * ts / 2, ts + y * ts / 2)
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;
/// From a button's press to its drag and its release.
const DRAG: i32 = 3;
const RELEASE: i32 = 6;
const ENTER: i32 = 0x20d;

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0x0800, 0x1000, 0x2000, 0x4000]);
    let base = prop_oneof![
        12 => 0x209..=0x20c,
        8 => prop::sample::select(vec![ENTER, ENTER + 1]),
        2 => prop::sample::select(vec![0x08, 0x1b, 0x0d, 0x31, 0x61]),
        1 => prop::sample::select(vec![i32::from(b'h'), i32::from(b'H')]),
        4 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let lines = solution(p, desc);
    let columns = 2 * p.w - 1;
    let places: Vec<(i32, i32)> = (dots(p, desc).iter())
        .map(|&(at, _)| (at % columns + 1, at / columns + 1))
        .collect();
    let (w, h) = (p.w, p.h);
    let anywhere = move || (-ts..ts * (w + 3), -ts..ts * (h + 3));
    // Also just outside the grid.
    let point = move || (-1..=2 * w + 1, -1..=2 * h + 1);
    // Squares, dots, and now and then something else.
    let picked = {
        let places = places.clone();
        move || {
            let places = places.clone();
            prop_oneof![
                4 => any::<prop::sample::Index>().prop_map(move |i| {
                    if places.is_empty() { (1, 1) } else { places[i.index(places.len())] }
                }),
                3 => (0..w, 0..h).prop_map(|(x, y)| (2 * x + 1, 2 * y + 1)),
                1 => point(),
            ]
        }
    };

    let click = point().prop_map(move |at| {
        let at = pixel(ts, at);
        vec![input(at, LEFT), input(at, LEFT + RELEASE)]
    });
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let drag = (
        picked(),
        prop::collection::vec(
            prop_oneof![picked().prop_map(move |at| pixel(ts, at)), anywhere()],
            1..4,
        ),
        0..8_u8,
    )
        .prop_map(move |(from, path, end)| {
            let mut steps = vec![input(pixel(ts, from), RIGHT)];
            steps.extend(path.iter().map(|&at| input(at, RIGHT + DRAG)));
            if end > 0 {
                let at = path[path.len() - 1];
                steps.push(input(at, RIGHT + RELEASE));
            }
            steps
        });
    let part = (any::<prop::sample::Index>(), 1..30_usize).prop_map(move |(first, count)| {
        if lines.is_empty() {
            return Vec::new();
        }
        let first = first.index(lines.len());
        (lines[first..lines.len().min(first + count)].iter())
            .map(|at| input(pixel(ts, (at.x, at.y)), LEFT))
            .collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let raw_step = (
        prop::sample::select(vec!['E', 'E', 'E', 'U', 'U', 'M', 'A', 'A', 'A', 'a', 'S']),
        point(),
        picked(),
    )
        .prop_map(|(kind, (x, y), (dx, dy))| match kind {
            'S' => "S".to_owned(),
            'U' | 'M' => format!("{kind}{dx},{dy}"),
            'A' | 'a' => format!("{kind}{x},{y},{dx},{dy}"),
            _ => format!("{kind}{x},{y}"),
        });
    let raw = raw_step.prop_map(one);
    // Every step must be valid for the move to be, so of kinds that often are.
    let raw_steps = (
        any::<bool>(),
        prop::collection::vec(((1..2 * w, 1..2 * h), picked(), 0..3_u8), 1..5),
        any::<bool>(),
    )
        .prop_map(move |(is_solution, steps, has_end)| {
            let mut texts = Vec::new();
            if is_solution {
                texts.push("S".to_owned());
            }
            for ((x, y), (dx, dy), kind) in steps {
                texts.push(match kind {
                    0 if (x + y) % 2 != 0 => format!("E{x},{y}"),
                    1 => format!("a{x},{y},{dx},{dy}"),
                    _ => format!("A{x},{y},{dx},{dy}"),
                });
            }
            let end = if has_end { ";" } else { "" };
            one(texts.join(";") + end)
        });
    let odd = prop::sample::select(vec![
        "",
        ";",
        "S;",
        "SS",
        "S;S",
        "E",
        "E2",
        "E2,1;;E2,1",
        "E2,1 ",
        "E 2, 1",
        "E2 ,1",
        "E+2,1",
        "E4294967298,1",
        "E0,1",
        "E1,1",
        "E2,2",
        "E-2,1",
        "U1,1x",
        "A1,1,2",
        "e2,1",
        "D2,1",
        "M2,1",
        "X0,0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        12 => click,
        20 => press,
        20 => drag,
        1 => Just(vec![Step::Solve]),
        4 => part,
        6 => raw,
        3 => raw_steps,
        2 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(4), 3 => any_params(7)],
            prop_oneof![2 => 1..=48_i32, 1 => 49..=200_i32, 1 => Just(32)],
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

/// Clicks, and keys from the top left corner: both end with C's flash, and with
/// arrows on the way.
#[test]
fn winning_matches_c() {
    let ts = 32;
    for (_, &p) in Galaxies::presets().presets() {
        for seed in 0..2 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let lines = solution(p, &desc);
            let mut clicked = pair(p, &desc, ts).expect("same start");
            let mut typed = pair(p, &desc, ts).expect("same start");
            for pair in [&mut clicked, &mut typed] {
                pair.run(&[input((0, 0), i32::from(b'h'))])
                    .expect("same arrows");
            }
            typed.run(&[input((0, 0), ENTER)]).expect("the cursor");
            let mut cursor = (1, 1);
            for &Point { x, y } in &lines {
                clicked
                    .run(&[input(pixel(ts, (x, y)), LEFT)])
                    .expect("same play");
                let mut keys = Vec::new();
                for (from, to, back, forth) in
                    [(cursor.0, x, 0x20b, 0x20c), (cursor.1, y, 0x209, 0x20a)]
                {
                    let key = if to < from { back } else { forth };
                    keys.extend(vec![input((0, 0), key); from.abs_diff(to) as usize]);
                }
                keys.push(input((0, 0), ENTER));
                cursor = (x, y);
                typed.run(&keys).expect("same keys");
            }
            for mut pair in [clicked, typed] {
                assert_eq!(Galaxies::status(&pair.rust.cur), GameStatus::Won, "{p:?}");
                // It stays won.
                let Point { x, y } = lines[0];
                pair.run(&[input(pixel(ts, (x, y)), LEFT)])
                    .expect("same play");
                assert_eq!(Galaxies::status(&pair.rust.cur), GameStatus::Won, "{p:?}");
            }
        }
    }
}

/// Every pixel in and around the grid, for a click, a new arrow, the end of a drag
/// and a moved arrow, at any tile size.
#[test]
fn pixels_match_c() {
    let p = Params {
        w: 4,
        h: 3,
        difficulty: Difficulty::Normal,
    };
    // Dots in the middle of a square, on both kinds of edges and on a corner.
    let desc = write_dots(p, &[(0, false), (3, true), (13, false), (19, false)]);
    let mut state = start(p, &desc);
    let arrows = Galaxies::decode_move(&state, "A1,3,2,3;A7,3,6,3").ok();
    let moved = arrows.and_then(|mv| Galaxies::execute_move(&mut GameCtx::new(), &state, &mv));
    let text = moved.is_some().then_some("A1,3,2,3;A7,3,6,3");
    if let Some(moved) = moved {
        state = moved;
    }
    for ts in [1, 2, 3, 7, 10, 23, 31, 32, 33, 48, 64, 97, 200, 333] {
        let mut c = CSession::new(CGame::galaxies(), &encode(p), &desc, ts);
        if let Some(text) = text {
            assert!(c.execute(text));
        }
        let mut ui = Galaxies::new_ui(None);
        assert_eq!(Galaxies::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Galaxies::new_drawstate(&state);
        Galaxies::set_size(&mut ds, &p, ts);
        let step = (ts as usize / 24).max(1);
        // The first dot.
        let dot = pixel(ts, (1, 1));
        for y in (-ts..ts * (p.h + 3)).step_by(step) {
            for x in (-ts..ts * (p.w + 3)).step_by(step) {
                for ((x, y), raw) in [
                    ((x, y), LEFT),
                    ((x, y), RIGHT),
                    (dot, RIGHT + RELEASE),
                    (dot, RIGHT),
                    ((x, y), RIGHT + DRAG),
                    ((x, y), RIGHT + RELEASE),
                    ((0, 0), 0x209 + (x + y).rem_euclid(4)),
                ] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Galaxies::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Galaxies>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Galaxies::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                }
            }
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    // Without modifiers on mouse buttons, as front ends send none.
    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            ((-1..=15_i32, -1..=15_i32), prop_oneof![
                3 => key(),
                2 => prop::sample::select(vec![LEFT, RIGHT, RIGHT + DRAG, RIGHT + RELEASE]),
                // Undo, redo and Solve.
                1 => prop::sample::select(vec![0x1a, 0x12, 0x13]),
            ]),
            0..60,
        ),
    ) {
        let mut c = CMidend::new(CGame::galaxies(), &seed, true);
        let mut r = Midend::<Galaxies>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        let ts = 32;
        let size = 9 * ts;
        c.size(size, size, false, 1.0);
        r.size(size, size, false, 1.0);
        for (at, button) in steps {
            let is_mouse = matches!(button & 0x7ff, 0x200..=0x208);
            let button = if is_mouse { button & 0x7ff } else { button };
            let (x, y) = pixel(ts, at);
            r.process_key(x, y, Button::from_raw(button).expect("a button"));
            c.process_key(x, y, button);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            make_thin(ts, &mut frame.calls);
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
        ["7", "7", "0"],
        ["6", "5", "1"],
        ["5", "8", "1"],
        ["3", "3", "0"],
        ["2", "8", "0"],
        ["8", "2", "1"],
        ["99999", "99999", "0"],
        [" 5x", "7", "0"],
        ["", "-1", "0"],
    ] {
        let mut c = CMidend::new(CGame::galaxies(), b"dialog", true);
        let mut r = Midend::<Galaxies>::new(b"dialog", true, MidendOptions::default());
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
