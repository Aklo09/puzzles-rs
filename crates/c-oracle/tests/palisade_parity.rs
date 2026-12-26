//! Differential tests: the Rust `palisade` module against C's `palisade.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes, give C's
//!   description and aux data; mutated descriptions validate alike.
//! * The solver, on arbitrary clues, which may contradict each other: the same
//!   move or the same error.
//! * Play: random scripts of clicks, arrow and select keys with modifiers,
//!   parts of the solution, solutions, raw moves (which may put a wall and a
//!   mark on one edge, or only on one side of it) and junk, on generated and
//!   on arbitrary puzzles, compared step by step by the shared driver
//!   (`common/mod.rs`).
//! * Draw traces up to 48 pixels a tile. Above, the cursor's lines are wider
//!   than C's; picture sizes, cursor locations and clicks are compared.
//! * Winning by clicks and by keys, with the completion flash.
//! * The Custom dialog, and play with every setting of the two preferences,
//!   through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{Pair, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::palisade::{Move, Palisade, Params, State};

/// C's colour for each of the port's: clues and the cursor are drawn in
/// that of the walls (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 2, 2];

/// Column and row steps, by C's number of a side.
const STEPS: [(i32, i32); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];

/// C's verdict on a description. It writes its message about a wrong character
/// to a static buffer, which only one test at a time may use.
fn c_validate_desc(p: Params, desc: &str) -> Result<(), String> {
    static BUFFER: Mutex<()> = Mutex::new(());
    let _guard = BUFFER.lock().unwrap_or_else(PoisonError::into_inner);
    CGame::palisade().validate_desc(&encode(p), desc)
}

fn encode(p: Params) -> String {
    Palisade::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Palisade::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Palisade::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Palisade>, TestCaseError> {
    Pair::with_c_colours(CGame::palisade(), &p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Palisade::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::palisade().presets());
    assert_eq!(rust.len(), 4);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs), so what follows
    /// the last one doesn't start with a digit.
    #[test]
    fn params_decode_encode_validate_match(
        s in "([0-9]{0,9}[xn +-]){0,3}[0-9]{0,9}([a-z,:#][a-z0-9,:#]?)?",
        full: bool,
    ) {
        let c = CGame::palisade();
        let mut p = Palisade::default_params();
        Palisade::decode_params(&mut p, &s);
        prop_assert_eq!(Palisade::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Palisade::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in -1..=6_i32,
        h in prop_oneof![4 => -1..=6_i32, 1 => 715_827_880..=715_827_885, 1 => Just(i32::MAX)],
        region in prop_oneof![4 => -1..=12_i32, 1 => Just(i32::MAX)],
        full: bool,
    ) {
        for (w, h) in [(w, h), (h, w)] {
            let s = format!("{w}x{h}n{region}");
            // Both read the string, as C stops at a minus sign inside it.
            let mut p = Palisade::default_params();
            Palisade::decode_params(&mut p, &s);
            let rust = Palisade::validate_params(&p, full).map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, CGame::palisade().validate_params(&s, full), "{}", s);
        }
    }
}

/// Sizes with a region size that divides the grid, but which may be too small
/// or too large to generate.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max, any::<prop::sample::Index>()).prop_map(|(w, h, index)| {
        let regions: Vec<_> = (1..=w * h).filter(|region| w * h % region == 0).collect();
        let region = regions[index.index(regions.len())];
        Params { w, h, region }
    })
}

fn generated_params(max: i32) -> impl Strategy<Value = Params> {
    any_params(max).prop_filter("can be generated", |p| {
        Palisade::validate_params(p, true).is_ok()
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

/// Eight threads share the seeds, as the largest preset takes a while.
#[test]
fn presets_generate_c_descriptions() {
    let check = |first: usize| {
        for (_, &p) in Palisade::presets().presets() {
            for seed in (first..40).step_by(8) {
                let seed = format!("{seed}");
                let c = CGame::palisade().new_desc(&encode(p), seed.as_bytes(), true);
                let rust = rust_desc(p, seed.as_bytes());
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
    fn random_params_generate_c_descriptions(p in generated_params(8), seed in seed()) {
        let c = CGame::palisade().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in generated_params(6),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec![
            'a', 'y', 'z', 'A', '`', '{', '~', '0', '4', '5', '9', '/', ':', ' ', '\u{7f}', '\t',
        ]),
    ) {
        let (mut desc, _) = rust_desc(p, &seed);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Palisade::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, c_validate_desc(p, &desc), "{}", desc);
        if valid {
            let state = start(p, &desc);
            let mut c = CSession::new(CGame::palisade(), &encode(p), &desc, 32);
            prop_assert_eq!(Palisade::text_format(&state), c.text_format(), "{}", desc);
        }
    }
}

/// Random clues, or a generated puzzle if the parameters allow it.
fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let n = (p.w * p.h) as usize;
    let clue = prop_oneof![
        6 => Just('a'),
        1 => Just('1'),
        2 => Just('2'),
        2 => Just('3'),
        1 => prop::sample::select(vec!['0', '4']),
    ];
    let arbitrary = prop::collection::vec(clue, n).prop_map(|clues| clues.into_iter().collect());
    let generated = seed().prop_map(move |seed| {
        if Palisade::validate_params(&p, true).is_ok() {
            rust_desc(p, &seed).0
        } else {
            String::new()
        }
    });
    prop_oneof![1 => arbitrary, 2 => generated]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(8).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = start(p, &desc);
        let rust = Palisade::solve(&state, &state, None)
            .map(|mv| encode_move::<Palisade>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::palisade(), &encode(p), &desc, 32).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// The wall bits of a solution, if there is one.
fn solution(p: Params, desc: &str) -> Option<Vec<u8>> {
    let state = start(p, desc);
    match Palisade::solve(&state, &state, None) {
        Ok(Move::Solve(walls)) => Some(walls),
        _ => None,
    }
}

/// The move that changes the wall (or with `<< 4`, the mark) on a side, in
/// both squares.
fn edge(x: i32, y: i32, side: usize, shift: u8) -> String {
    let (dx, dy) = STEPS[side];
    let (near, far) = (1 << side << shift, 1 << (side ^ 2) << shift);
    format!("F{x},{y},{near}F{},{},{far}", x + dx, y + dy)
}

/// The moves that draw the walls of a solution right of and below a square.
fn solution_edges(p: Params, walls: &[u8], square: usize) -> Vec<Step> {
    let (x, y) = (square as i32 % p.w, square as i32 / p.w);
    [(1, x + 1 < p.w), (2, y + 1 < p.h)]
        .into_iter()
        .filter(|&(side, inside)| inside && walls[square] & (1 << side) != 0)
        .map(|(side, _)| Step::Execute(edge(x, y, side, 0)))
        .collect()
}

/// Button codes as the mid-end passes them on.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0x1000, 0x2000, 0x3000, 0x4000]);
    let base = prop_oneof![
        8 => prop::sample::select(vec![0x200, 0x202]),
        1 => 0x200..=0x208,
        8 => 0x209..=0x20c,
        5 => prop::sample::select(vec![0x20d, 0x20e]),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x61, 0x31]),
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

fn input(p: Params, tilesize: i32) -> impl Strategy<Value = Step> {
    (
        -2..tilesize * (p.w + 1) + 2,
        -2..tilesize * (p.h + 1) + 2,
        button(),
    )
        .prop_map(|(x, y, button)| Step::Input { x, y, button })
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, tilesize: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let n = (p.w * p.h) as usize;
    let walls = solution(p, desc);
    let solve = (0..n, 1..=n).prop_map(move |(first, count)| match &walls {
        Some(walls) => (first..n.min(first + count))
            .flat_map(|square| solution_edges(p, walls, square))
            .collect(),
        None => vec![Step::Solve],
    });
    // Often outside the grid, as from a damaged file.
    let one = |text: String| vec![Step::Execute(text)];
    let edges = (0..p.w, 0..p.h, 0..4_usize, prop::sample::select(vec![0, 4]))
        .prop_map(move |(x, y, side, shift)| one(edge(x, y, side, shift)));
    let raw = (-1..=p.w, 0..p.h, prop_oneof![0..=255_i32, -300..=300_i32])
        .prop_map(move |(x, y, flags)| one(format!("F{x},{y},{flags}")));
    let filled = prop::collection::vec(0..16_u8, n).prop_map(move |walls| {
        let chars = walls.iter().map(|&walls| char::from(b'@' + walls));
        one(format!("S{}", chars.collect::<String>()))
    });
    let odd = prop::sample::select(vec![
        "",
        "F",
        "F0",
        "F0,0",
        "F0,0,",
        "F0,0,16",
        "F0,0,16F",
        "F 0, 0,+16",
        "F0 ,0,16",
        "F0,0,16 ",
        "F0,0,1",
        "F-1,0,16",
        "S",
        "S@",
        "s@",
        "F0,0,0",
        "F00,000,016",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        24 => input(p, tilesize).prop_map(|step| vec![step]),
        1 => Just(vec![Step::Solve]),
        3 => solve,
        8 => edges,
        3 => raw,
        1 => filled,
        2 => odd,
    ];
    prop::collection::vec(step, 0..50)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(3), 4 => any_params(7)],
            prop_oneof![1 => 1..=48_i32, 1 => Just(48)],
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

/// Above 48 pixels a tile the cursor's lines are wider than C's, but the size
/// of the picture, where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params {
        w: 4,
        h: 3,
        region: 3,
    };
    let state = start(p, "l");
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::palisade(), &encode(p), "l", ts);
        let mut ui = Palisade::new_ui(None);
        assert_eq!(Palisade::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Palisade::new_drawstate(&state);
        Palisade::set_size(&mut ds, &p, ts);
        for y in (0..ts * 4).step_by(7) {
            for x in (0..ts * 5).step_by(7) {
                // A click, and an arrow key that shows the cursor there.
                for raw in [0x200, 0x209 + (x + y) % 4] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Palisade::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Palisade>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Palisade::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                }
            }
        }
    }
}

/// Clicks on the walls, and the keyboard cursor on its way through every edge:
/// both end with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 48;
    let input = |x: i32, y: i32, button: i32| Step::Input { x, y, button };
    for (_, &p) in Palisade::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let walls = solution(p, &desc).expect("a solution");
            let wall = |x: i32, y: i32, side: u8| walls[(y * p.w + x) as usize] & side != 0;

            let mut clicked = pair(p, &desc, ts).expect("same start");
            // From (1, 1), row by row in half squares and back.
            let mut typed = pair(p, &desc, ts).expect("same start");
            typed.run(&[input(0, 0, 0x20d)]).expect("shows the cursor");
            for hy in 1..2 * p.h {
                let forwards = hy % 2 != 0;
                for i in 1..2 * p.w {
                    let hx = if forwards { i } else { 2 * p.w - i };
                    let is_wall = match (hx % 2, hy % 2) {
                        (0, 1) => wall(hx / 2, hy / 2, 8),
                        (1, 0) => wall(hx / 2, hy / 2, 1),
                        _ => false,
                    };
                    let mut keys = Vec::new();
                    if is_wall {
                        let (x, y) = (ts / 2 + hx * ts / 2 + 1, ts / 2 + hy * ts / 2 + 1);
                        clicked.run(&[input(x, y, 0x200)]).expect("same play");
                        keys.push(input(0, 0, 0x20d));
                    }
                    if i < 2 * p.w - 1 {
                        keys.push(input(0, 0, if forwards { 0x20c } else { 0x20b }));
                    } else {
                        keys.push(input(0, 0, 0x20a));
                    }
                    typed.run(&keys).expect("same keys");
                }
            }
            for pair in [clicked, typed] {
                assert_eq!(Palisade::status(&pair.rust.cur), GameStatus::Won, "{p:?}");
            }
        }
    }
}

/// Aux data is the solution. If a damaged save file has something else, C's
/// mid-end asserts, and the port solves the puzzle.
#[test]
fn aux_is_used_like_in_c() {
    let p = Palisade::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::palisade(), &encode(p), &desc, 48);
    let rust = |aux: Option<&str>| {
        Palisade::solve(&state, &state, aux)
            .map(|mv| encode_move::<Palisade>(&mv))
            .map_err(|e| e.message().to_owned())
    };
    let aux = aux.expect("generated with aux data");
    assert_eq!(rust(Some(&aux)), c.solve(Some(&aux)));
    assert_eq!(rust(None), c.solve(None));
    for damaged in ["", "S", "S@@", "Sabcdefghijklmnopqrstuvwxy", "x"] {
        let solved = rust(Some(damaged));
        assert!(damaged.is_empty() || solved == rust(None), "{damaged}");
    }
}

// ---------------------------------------------------------------------
// The mid-end

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    /// Both mid-ends with a preferences file: what they save, and play.
    #[test]
    fn preferences_match_c(
        prefs in prop::sample::select(vec![
            "",
            "cursor-mode=half\n",
            "cursor-mode=full\n",
            "clear-complete-regions=true\n",
            "clear-complete-regions=false\n",
            "cursor-mode=full\nclear-complete-regions=true\n",
            "cursor-mode=x\nclear-complete-regions=2\n",
        ]),
        seed in seed(),
        steps in {
            let walls = (0..25_usize).prop_map(|square| (true, square, 0, 0, 0));
            let other = (-2..290_i32, -2..290_i32, button())
                .prop_map(|(x, y, button)| (false, 0, x, y, button));
            prop::collection::vec(prop_oneof![2 => walls, 3 => other], 0..60)
        },
    ) {
        let mut c = CMidend::new(CGame::palisade(), &seed, true);
        let mut r = Midend::<Palisade>::new(&seed, true, MidendOptions::default());
        let c_load = c.load_prefs(prefs.as_bytes());
        let r_load = r.load_prefs(&mut prefs.as_bytes()).map_err(|e| e.to_string());
        prop_assert_eq!(r_load, c_load);
        c.new_game();
        c.size(293, 293, false, 1.0);
        r.new_game();
        r.size(293, 293, false, 1.0);
        let mut saved = Vec::new();
        r.save_prefs(&mut saved).expect("written to memory");
        prop_assert_eq!(saved, c.save_prefs());

        let p = Palisade::default_params();
        let id = r.get_game_id().expect("a game");
        prop_assert_eq!(Some(id.clone()), c.get_game_id());
        let (_, desc) = id.split_once(':').expect("a descriptive ID");
        let walls = solution(p, desc).expect("a solution");
        let mut keys = Vec::new();
        for (is_wall, square, x, y, button) in steps {
            if !is_wall {
                keys.push((x, y, button));
                continue;
            }
            let (column, row) = (square as i32 % 5, square as i32 / 5);
            for (side, x, y) in [
                (1, 24 + 48 * (column + 1) + 1, 48 + 48 * row),
                (2, 48 + 48 * column, 24 + 48 * (row + 1) + 1),
            ] {
                if walls[square] & (1 << side) != 0 {
                    keys.push((x, y, 0x200));
                }
            }
        }
        for (x, y, button) in keys {
            r.process_key(x, y, Button::from_raw(button).expect("a button"));
            c.process_key(x, y, button);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut common::CColours::new(&mut frame, C_COLOURS));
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
        ["8", "6", "6"],
        ["1", "6", "2"],
        ["4", "4", "2"],
        ["4", "4", "3"],
        ["4", "4", "16"],
        ["0", "8", "4"],
        ["7", "-1", "7"],
        ["5", "5", "0"],
        ["65536", "65536", "4"],
        [" 5x", "+6", "5n"],
    ] {
        let mut c = CMidend::new(CGame::palisade(), b"dialog", true);
        let mut r = Midend::<Palisade>::new(b"dialog", true, MidendOptions::default());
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
