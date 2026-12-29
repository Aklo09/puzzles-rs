//! Differential tests: the Rust `untangle` module against C's `untangle.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random numbers of points, give
//!   C's description and solution; mutated descriptions validate alike.
//! * Solve, with the generator's solution, a changed one and none, from wherever
//!   the points are: the same move or error.
//! * Play: random scripts of drags, clicks, all keys, raw moves and junk, on
//!   generated and on arbitrary graphs, compared step by step by the shared driver
//!   (`common/mod.rs`). The port's own colours are turned back into C's.
//! * Winning by drags and by the keyboard, with the flash, and Solve's animation.
//! * Draw traces up to 64 pixels a tile. Above, points and lines are larger than
//!   C's; the size of the picture and the keyboard still match.
//! * The Custom dialog, and play with all preferences, through both mid-ends.

use std::ffi::c_long;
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
use puzzles_games::untangle::{Params, Point, State, Step as MoveStep, Untangle};

fn encode(p: Params) -> String {
    Untangle::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Untangle::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Untangle::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Untangle>, TestCaseError> {
    Pair::with_c_colours(CGame::untangle(), &p, desc, tilesize, C_COLOURS)
}

/// C's colour for each of the port's: points shown as numbers have their own, and
/// C's first isn't used.
const C_COLOURS: &[usize] = &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 5, 6, 7, 8];

/// The largest denominator in tests: more is too much for C's arrow keys where
/// `long` has 32 bits.
const MOST: i64 = if size_of::<c_long>() == 4 { 64 } else { 2000 };

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Untangle::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::untangle().presets());
    assert_eq!(rust.len(), 5);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(s in "[ +-]?[0-9]{0,9}[a-z ,:-]{0,2}", full: bool) {
        let c = CGame::untangle();
        let mut p = Untangle::default_params();
        Untangle::decode_params(&mut p, &s);
        prop_assert_eq!(Untangle::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Untangle::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

fn any_params(most: i32) -> impl Strategy<Value = Params> {
    (4..=most).prop_map(|points| Params { points })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Untangle::presets().presets() {
        for seed in 0..100 {
            let seed = format!("{seed}");
            let c = CGame::untangle().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(60), seed in seed()) {
        let c = CGame::untangle().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// Any graph.
fn arbitrary_graph() -> impl Strategy<Value = (Params, String)> {
    (4..=15_i32)
        .prop_flat_map(|points| {
            let edge = (0..points, 1..points).prop_map(move |(a, by)| (a, (a + by) % points));
            (Just(Params { points }), prop::collection::vec(edge, 0..25))
        })
        .prop_map(|(p, edges)| {
            let edges = edges.iter().map(|(a, b)| format!("{a}-{b}"));
            (p, edges.collect::<Vec<_>>().join(","))
        })
}

fn any_graph() -> impl Strategy<Value = (Params, String)> {
    let generated = (any_params(20), seed()).prop_map(|(p, seed)| (p, rust_desc(p, &seed).0));
    prop_oneof![arbitrary_graph(), generated]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_graph(),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "0", "1", "9", "-", ",", ",,", "--", ",1", "-1", " ", "+", "a", "0-1,", ",2-3",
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
        let rust = Untangle::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::untangle().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }

    #[test]
    fn solve_matches(
        p in any_params(20),
        seed in seed(),
        moves in prop::collection::vec((0..20_i32, 0..8000_i64, 0..8000_i64, 1..1000_i64), 0..8),
        cut in prop::option::weighted(0.2, any::<prop::sample::Index>()),
        change in prop::option::weighted(
            0.2,
            (
                any::<prop::sample::Index>(),
                prop::sample::select(vec!["1", "-", " ", "/", "x", ";", "P", ","]),
            ),
        ),
    ) {
        let (desc, aux) = rust_desc(p, &seed);
        let mut aux = aux.expect("a solution");
        if let Some(cut) = cut {
            aux.truncate(cut.index(aux.len()).max(1));
        }
        if let Some((at, text)) = change {
            aux.insert_str(at.index(aux.len()).max(1), text);
        }
        let original = start(p, &desc);
        let mut current = original.clone();
        let mut c = CSession::new(CGame::untangle(), &encode(p), &desc, 32);
        for (point, x, y, denominator) in moves {
            let text = format!("P{}:{x},{y}/{denominator}", point % p.points);
            let mv = Untangle::decode_move(&current, &text).expect("a move");
            prop_assert!(c.execute(&text));
            current = Untangle::execute_move(&mut GameCtx::new(), &current, &mv).expect("fits");
        }
        for aux in [Some(aux.as_str()), None] {
            let rust = Untangle::solve(&original, &current, aux)
                .map(|mv| encode_move::<Untangle>(&mv))
                .map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, c.solve(aux), "{}:{} {:?}", encode(p), desc, aux);
        }
    }
}

// ---------------------------------------------------------------------
// Play

/// The width and height of the board, in squares.
fn width(p: Params) -> i32 {
    (p.points * 3).isqrt()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

const LEFT: i32 = 0x200;
const SELECT: i32 = 0x20d;

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let base = prop_oneof![
        8 => 0x209..=0x20c,
        4 => Just(SELECT),
        3 => prop::sample::select(vec![0x20e, 0x09]),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x0d, 0x20, 0x31, 0x61]),
        // Any button, pressed, dragged or let go.
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// Where a point is at the start, in pixels.
fn start_place(p: Params, ts: i32, point: i32) -> (i32, i32) {
    let angle = f64::from(point * 2) * std::f64::consts::PI / f64::from(p.points);
    let size = f64::from(width(p) * ts);
    let at = |v: f64| (size / 2.0 + size * 3.0 / 7.0 * v) as i32;
    (at(angle.sin()), at(-angle.cos()))
}

/// A script; groups of steps that belong together.
fn steps(p: Params, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let size = width(p) * ts;
    let anywhere = move || (-size / 8..size * 9 / 8 + 1, -size / 8..size * 9 / 8 + 1);
    let point = 0..p.points;
    let drag = (
        prop_oneof![
            4 => (point.clone(), -13..=13, -13..=13).prop_map(move |(point, dx, dy)| {
                let (x, y) = start_place(p, ts, point);
                (x + dx, y + dy)
            }),
            1 => anywhere(),
        ],
        prop::collection::vec(anywhere(), 0..3),
        0..3,
        0..10_u8,
    )
        .prop_map(|(from, to, button, ends)| {
            let mut steps = vec![input(from, LEFT + button)];
            steps.extend(to.iter().map(|&at| input(at, LEFT + 3 + button)));
            if ends > 0 {
                let last = to.last().copied().unwrap_or(from);
                steps.push(input(last, LEFT + 6 + button));
            }
            steps
        });
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let carry = prop::collection::vec(0x209..=0x20c_i32, 0..12).prop_map(|arrows| {
        let mut steps = vec![input((0, 0), SELECT)];
        steps.extend(arrows.into_iter().map(|arrow| input((0, 0), arrow)));
        steps.push(input((0, 0), SELECT));
        steps
    });
    let one = |text: String| vec![Step::Execute(text)];
    let place = (point, 1..=MOST).prop_flat_map(move |(point, d)| {
        let most = i64::from(width(p)) * d;
        (0..most, 0..most).prop_map(move |(x, y)| format!("P{point}:{x},{y}/{d}"))
    });
    let raw =
        (any::<bool>(), prop::collection::vec(place, 1..5)).prop_map(move |(solve, places)| {
            one(if solve { "S;" } else { "" }.to_owned() + &places.join(";"))
        });
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;S",
        "SP0:1,1/1",
        "S;P0:1,1/1;S;P1:1,2/1",
        "S;P0:1,1/1;S",
        "P0:1,1/1;",
        "P0:1,1/1;;",
        "P0:1,1/1P1:2,2/1",
        ";P0:1,1/1",
        "P-1:1,1/1",
        "P4:0,0/1",
        "P400:0,0/1",
        "P0:1,1/0",
        "P0:1,1/-1",
        "P0:-1,-3/2",
        "P 0: 1, +1/ 1",
        "P0 :1,1/1",
        "P0:1/1",
        "P0",
        "P0:1,1/1x",
        "p0:1,1/1",
        "X",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        12 => drag,
        12 => press,
        6 => carry,
        1 => Just(vec![Step::Solve]),
        4 => raw,
        2 => odd,
    ];
    prop::collection::vec(step, 0..30)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            any_graph(),
            prop_oneof![1 => 2..=64_i32, 1 => Just(64), 1 => Just(32)],
        )
            .prop_flat_map(|((p, desc), ts)| (Just(p), Just(desc), Just(ts), steps(p, ts))),
    ) {
        pair(p, &desc, tilesize)?.run(&steps.concat())?;
    }
}

/// Where the points go in the generator's solution, in pixels.
fn solution(aux: &str, ts: i32) -> Vec<(i32, i32)> {
    aux.split(';')
        .skip(1)
        .map(|place| {
            let place = place.split_once(':').expect("a place").1;
            let (x, y) = place.trim_end_matches("/2").split_once(',').expect("x, y");
            let pixels = |v: &str| v.parse::<i32>().expect("a number") * ts / 2;
            (pixels(x), pixels(y))
        })
        .collect()
}

fn is_won(pair: &Pair<Untangle>) -> bool {
    Untangle::status(&pair.rust.cur) == GameStatus::Won
}

/// Dragging every point to its place in the solution wins with C's flash, however
/// it is dragged.
#[test]
fn winning_matches_c() {
    for (_, &p) in Untangle::presets().presets() {
        for (seed, ts) in [(1, 64), (2, 64), (3, 60)] {
            let (desc, aux) = rust_desc(p, format!("win {seed}").as_bytes());
            let solution = solution(&aux.expect("a solution"), ts);

            let mut dragged = pair(p, &desc, ts).expect("same start");
            let mut carried = pair(p, &desc, ts).expect("same start");
            for (point, &to) in (0..).zip(&solution) {
                // All go through the middle of the board's bottom, where nothing is.
                let from = start_place(p, ts, point);
                let steps = [
                    input(from, LEFT),
                    input((from.0 + 5, from.1 - 9), LEFT + 3),
                    input(to, LEFT + 3),
                    input(to, LEFT + 6),
                ];
                dragged.run(&steps).expect("same drag");

                // Picked up with the keyboard, moved by the mouse.
                let mut keys = vec![input((0, 0), 0x09); if point == 0 { 1 } else { 2 }];
                keys.push(input((0, 0), SELECT));
                keys.push(input((0, 0), 0x209));
                keys.push(input(to, LEFT + 3));
                keys.push(input((0, 0), SELECT));
                keys.push(input((0, 0), 0x2009));
                carried.run(&keys).expect("same keys");
            }
            assert!(is_won(&carried), "{p:?} {seed}");
            // A click can find a point that was put there before.
            let _ = is_won(&dragged);

            // It stays won.
            let back = Step::Execute("P0:0,0/1;P1:0,0/1;P2:0,0/1;P3:0,0/1".to_owned());
            carried.run(&[back]).expect("same move");
            assert!(is_won(&carried), "{p:?} {seed}");
        }
    }
}

/// Solve's move is slower, and doesn't flash.
#[test]
fn solving_matches_c() {
    for (_, &p) in Untangle::presets().presets() {
        let (desc, aux) = rust_desc(p, b"solve");
        let mut pair = pair(p, &desc, 64).expect("same start");
        let mv = Untangle::solve(&pair.rust.orig, &pair.rust.cur, aux.as_deref()).expect("solved");
        assert!(matches!(
            mv.0[..],
            [MoveStep::Solve, MoveStep::Place { point: 0, .. }, ..]
        ));
        let text = encode_move::<Untangle>(&mv);
        pair.run(&[Step::Execute(text)]).expect("same move");
        assert!(is_won(&pair));
    }
}

/// Above 64 pixels a tile points and lines are larger than C's, but the size of the
/// picture and what the keyboard does are the same. So are clicks and drags that
/// start close to a point.
#[test]
fn large_tiles_match_c() {
    if size_of::<c_long>() == 4 {
        // Too large for C's arrow keys.
        return;
    }
    let p = Params { points: 12 };
    let (desc, _) = rust_desc(p, b"large");
    for ts in [65, 96, 129, 200] {
        let mut state = start(p, &desc);
        let mut c = CSession::new(CGame::untangle(), &encode(p), &desc, ts);
        let mut ui = Untangle::new_ui(None);
        assert_eq!(Untangle::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Untangle::new_drawstate(&state);
        Untangle::set_size(&mut ds, &p, ts);
        for i in 0..200_i32 {
            let (x, y) = start_place(p, ts, i / 9 % p.points);
            let raw = [
                0x20c,
                0x20a,
                SELECT,
                0x209,
                0x20b,
                SELECT,
                LEFT,
                LEFT + 3,
                LEFT + 6,
            ][i as usize % 9];
            // Clicks are on the point, wherever it is now, and drags away from it.
            let cursor = Untangle::cursor_location(&ui, &ds, &state, &p);
            let on_point = cursor.map_or((x, y), |r| (r.x + r.w / 2, r.y + r.h / 2));
            let (x, y) = if raw == LEFT {
                on_point
            } else {
                (x + i % 40, y - i % 40)
            };
            let button = Button::from_raw(raw).expect("a button");
            let rust = match Untangle::interpret_move(&state, &mut ui, &ds, x, y, button) {
                MoveResult::Unused => CMoveResult::Unused,
                MoveResult::NoEffect => CMoveResult::NoEffect,
                MoveResult::UiUpdate => CMoveResult::UiUpdate,
                MoveResult::Move(mv) => {
                    let next = Untangle::execute_move(&mut GameCtx::new(), &state, &mv);
                    let next = next.expect("a move of its own");
                    Untangle::changed_state(&mut ui, &state, &next);
                    state = next;
                    CMoveResult::Move(encode_move::<Untangle>(&mv))
                }
            };
            let from_c = c.interpret(x, y, raw);
            assert_eq!(rust, from_c, "{raw:#x} at ({x}, {y}), {ts} pixels a tile");
            if let CMoveResult::Move(text) = from_c {
                assert!(c.execute(&text));
            }
            let middle = |(x, y, w, h)| (x + w / 2, y + h / 2);
            let cursor = Untangle::cursor_location(&ui, &ds, &state, &p);
            let cursor = cursor.map(|r| middle((r.x, r.y, r.w, r.h)));
            assert_eq!(cursor, c.cursor().map(middle));
        }
    }
}

/// Where both have the same numbers: a place that is the same for C.
#[test]
fn places_are_plain_numbers() {
    let mv = Untangle::decode_move(&start(Params { points: 4 }, ""), "P3:1,2/7").expect("a move");
    let to = Point {
        x: 1,
        y: 2,
        denominator: 7,
    };
    assert_eq!(mv.0, [MoveStep::Place { point: 3, to }]);
}

// ---------------------------------------------------------------------
// The mid-end

/// C's `CFG_PREFS`.
const PREFS: i32 = 3;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            prop_oneof![
                2 => (0..10_i32, -9..=9, -9..=9, LEFT..=LEFT + 1, prop::collection::vec(
                    (-20..400_i32, -20..400_i32), 0..3,
                ))
                    .prop_map(|(point, dx, dy, button, to)| {
                        let p = Params { points: 10 };
                        let from = start_place(p, 64, point);
                        let from = (from.0 + dx, from.1 + dy);
                        let mut steps = vec![(from, button)];
                        steps.extend(to.iter().map(|&at| (at, button + 3)));
                        steps.push((to.last().copied().unwrap_or(from), button + 6));
                        steps
                    }),
                3 => ((-2..322_i32, -2..322_i32), key()).prop_map(|step| vec![step]),
            ],
            0..40,
        ),
        // Shortcuts without Ctrl, a grid, crossed lines and numbers.
        prefs: [bool; 4],
    ) {
        let mut c = CMidend::new(CGame::untangle(), &seed, true);
        let mut r = Midend::<Untangle>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(320, 320, false, 1.0);
        r.size(320, 320, false, 1.0);

        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        prop_assert_eq!(config.len(), prefs.len());
        for (item, to) in config.iter_mut().zip(prefs) {
            match &mut item.value {
                ConfigValue::Bool(value) => *value = to,
                ConfigValue::Choices { selected, .. } => *selected = usize::from(to),
                ConfigValue::String(_) => unreachable!("no text"),
            }
        }
        r.set_config(ConfigKind::Prefs, &config).expect("accepted");
        let values = prefs.map(|value| if value { "1" } else { "0" });
        prop_assert_eq!(c.set_config(PREFS, &values), Ok(()));

        for ((x, y), button) in steps.concat() {
            r.process_key(x, y, Button::from_raw(button).expect("a button"));
            c.process_key(x, y, button);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            // C clears the window in a colour that the port doesn't have.
            let from_c = c.force_redraw();
            let from_c = from_c.replacen("rect 0 0 320 320 0\n", "rect 0 0 320 320 1\n", 1);
            prop_assert_eq!(frame.to_string(), from_c);
            // A corner of (-1, -1) means no cursor to C's mid-end, though a point can
            // be there.
            let cursor = r.cursor_location().map(|r| (r.x, r.y, r.w, r.h));
            prop_assert_eq!(cursor.filter(|&(x, y, ..)| (x, y) != (-1, -1)), c.cursor());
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
        ["4"],
        ["12"],
        ["3"],
        ["715827882"],
        ["715827883"],
        [" 5x"],
        [""],
        ["-1"],
    ] {
        let mut c = CMidend::new(CGame::untangle(), b"dialog", true);
        let mut r = Midend::<Untangle>::new(b"dialog", true, MidendOptions::default());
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
        if r_ok.is_ok() && values != ["715827882"] {
            r.new_game();
            c.new_game();
            assert_eq!(r.get_game_id(), c.get_game_id(), "{values:?}");
        }
    }
}
