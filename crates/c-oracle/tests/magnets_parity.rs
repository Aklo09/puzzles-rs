//! Differential tests: the Rust `magnets` module against C's `magnets.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes, give C's
//!   description and aux data; mutated descriptions validate alike.
//! * The solver, on generated puzzles with some numbers changed or left out and on
//!   arbitrary ones, also with magnets already there: the same move or error.
//! * Play: random scripts of clicks on dominoes and numbers, the cursor keys,
//!   parts of the solution, raw moves and junk, on generated and on arbitrary
//!   puzzles, compared step by step by the shared driver (`common/mod.rs`). The
//!   port's own colours are turned back into C's, and its thick crosses into thin
//!   ones.
//! * Winning by clicks and by keys, with the completion flash.
//! * The Custom dialog, and play, through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CSession};
use common::{CColours, Pair, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{DrawCall, RecordingDrawing};
use puzzles_core::game::{Game, GameCtx, GameStatus};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::magnets::{
    Charge, Difficulty, Magnets, Move, Params, Square, State, Step as MoveStep,
};

fn encode(p: Params) -> String {
    Magnets::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Magnets::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Magnets::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Magnets>, TestCaseError> {
    let c_calls = move |calls: &mut Vec<DrawCall>| c_draws(tilesize, calls);
    Pair::with_c_calls(CGame::magnets(), &p, desc, tilesize, C_COLOURS, c_calls)
}

/// C's colour for each of the port's: the symbols on dominoes and at the cursor
/// have their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 0, 4, 3, 4, 10];
const C_BACKGROUND: usize = 0;

/// Turns the port's calls into C's. C clears each square twice, and draws the
/// crosses with thin lines.
fn c_draws(ts: i32, calls: &mut Vec<DrawCall>) {
    let mut c = Vec::new();
    let mut is_first = true;
    for (i, call) in calls.iter().enumerate() {
        match call {
            DrawCall::Rect {
                w,
                h,
                colour: C_BACKGROUND,
                ..
            } if is_first && (*w, *h) == (ts, ts) => {
                // Around the grid there is a number next, which C clears once.
                if !matches!(calls.get(i + 1), Some(DrawCall::Text { .. })) {
                    c.push(call.clone());
                }
                c.push(call.clone());
            }
            DrawCall::Polygon {
                points, outline, ..
            } => c.push(DrawCall::Line {
                x1: points[0].0,
                y1: points[1].1,
                x2: points[2].0,
                y2: points[3].1,
                colour: *outline,
            }),
            _ => c.push(call.clone()),
        }
        is_first = matches!(call, DrawCall::Update { .. });
    }
    *calls = c;
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Magnets::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::magnets().presets());
    assert_eq!(rust.len(), 8);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9})?(d[etxS]?)?S?[a-zS ,:]{0,2}",
        full: bool,
    ) {
        let c = CGame::magnets();
        let mut p = Magnets::default_params();
        Magnets::decode_params(&mut p, &s);
        prop_assert_eq!(Magnets::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Magnets::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in prop_oneof![-2..=6_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
        h in prop_oneof![-2..=6_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
        letters in prop::sample::select(vec!["", "de", "dt", "dtS"]),
    ) {
        let s = format!("{w}x{h}{letters}");
        let mut p = Magnets::default_params();
        Magnets::decode_params(&mut p, &s);
        let rust = Magnets::validate_params(&p, true).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::magnets().validate_params(&s, true), "{}", s);
    }
}

/// Valid sizes. Some of the smallest have no puzzle of their difficulty, or take
/// long to find one, so they are only for descriptions.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    let difficulty = prop::sample::select(vec![Difficulty::Easy, Difficulty::Tricky]);
    (2..=max, 2..=max, difficulty, any::<bool>())
        .prop_map(|(w, h, difficulty, strip_clues)| Params {
            w,
            h,
            difficulty,
            strip_clues,
        })
        .prop_filter("too small", |p| Magnets::validate_params(p, true).is_ok())
}

fn is_large(p: Params) -> bool {
    p.w.min(p.h) >= 4 && p.w.max(p.h) >= 5
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Magnets::presets().presets() {
        for seed in 0..40 {
            let seed = format!("{seed}");
            let c = CGame::magnets().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(9).prop_filter("slow", |&p| is_large(p)),
        seed in seed(),
    ) {
        let c = CGame::magnets().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// Lays dominoes where it can, in the order of `turns`, and leaves other squares
/// without.
fn layout(p: Params, turns: &[u8]) -> String {
    let (w, h) = (p.w as usize, p.h as usize);
    let mut letters = vec![b'*'; w * h];
    for (i, turn) in turns.iter().enumerate() {
        if letters[i] != b'*' {
            continue;
        }
        if *turn < 5 && i % w + 1 < w && letters[i + 1] == b'*' {
            (letters[i], letters[i + 1]) = (b'L', b'R');
        } else if *turn < 10 && i + w < w * h {
            (letters[i], letters[i + w]) = (b'T', b'B');
        }
    }
    letters.into_iter().map(char::from).collect()
}

/// Any dominoes, and small numbers, of which some are left out.
fn arbitrary_desc(p: Params) -> impl Strategy<Value = String> {
    let count = (p.w + p.h) as usize;
    let number = prop::sample::select("......01112223345aZ".chars().collect::<Vec<_>>());
    let numbers = prop::collection::vec(number, 2 * count);
    let turns = prop::collection::vec(0..11_u8, (p.w * p.h) as usize);
    (numbers, turns).prop_map(move |(numbers, turns)| {
        let mut desc = String::new();
        for (i, number) in numbers.into_iter().enumerate() {
            desc.push(number);
            if [p.w as usize - 1, count - 1].contains(&(i % count)) {
                desc.push(',');
            }
        }
        desc + &layout(p, &turns)
    })
}

/// A generated puzzle, sometimes with another number somewhere, or with some left
/// out.
fn altered_desc(p: Params) -> impl Strategy<Value = String> {
    let place = any::<prop::sample::Index>();
    let changes = prop_oneof![
        2 => Just(Vec::new()),
        1 => prop::collection::vec((place, prop::sample::select(vec!['.', '.', '0', '1', '2', '3'])), 1..4),
    ];
    (seed(), changes).prop_map(move |(seed, changes)| {
        let mut desc: Vec<char> = rust_desc(p, &seed).0.chars().collect();
        for (at, number) in changes {
            let at = at.index(2 * (p.w + p.h) as usize + 3);
            if desc[at] != ',' {
                desc[at] = number;
            }
        }
        desc.into_iter().collect()
    })
}

fn any_desc(p: Params) -> BoxedStrategy<String> {
    if is_large(p) {
        prop_oneof![1 => arbitrary_desc(p), 3 => altered_desc(p)].boxed()
    } else {
        arbitrary_desc(p).boxed()
    }
}

/// Parameters and a description that C takes.
fn puzzle(max: i32) -> impl Strategy<Value = (Params, String)> {
    any_params(max)
        .prop_flat_map(|p| (Just(p), any_desc(p)))
        .prop_filter("numbers too large", |(p, desc)| {
            Magnets::validate_desc(p, desc).is_ok()
        })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in prop_oneof![any_params(4), any_params(8)]
            .prop_flat_map(|p| (Just(p), any_desc(p))),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "L", "R", "T", "B", "*", ",", ",,", ".", "0", "9", "a", "z", "A", "Z", "-", "LR", "é",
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
        let rust = Magnets::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::magnets().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32)?;
        }
    }
}

// ---------------------------------------------------------------------
// The solver

/// Any contents for a few squares, as a move.
fn some_magnets(p: Params) -> impl Strategy<Value = String> {
    let sign = prop::sample::select(vec!['+', '-', '.', '?']);
    prop::collection::vec((sign, 0..p.w, 0..p.h), 0..5).prop_map(|steps| {
        let steps = steps.iter().map(|(sign, x, y)| format!("{sign}{x},{y}"));
        steps.collect::<Vec<_>>().join(";")
    })
}

fn solve_like_c(p: Params, desc: &str, before: &str) -> Result<(), TestCaseError> {
    let original = start(p, desc);
    let mut c = CSession::new(CGame::magnets(), &encode(p), desc, 32);
    let mut state = original.clone();
    if let Ok(mv) = Magnets::decode_move(&original, before)
        && let Some(next) = Magnets::execute_move(&mut GameCtx::new(), &original, &mv)
    {
        prop_assert!(c.execute(before), "{}", before);
        state = next;
    }
    let rust = Magnets::solve(&original, &state, None)
        .map(|mv| encode_move::<Magnets>(&mv))
        .map_err(|e| e.message().to_owned());
    prop_assert_eq!(rust, c.solve(None), "{}:{} {}", encode(p), desc, before);
    Ok(())
}

// Two tests, so that they run at the same time.
proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn solver_matches((p, desc) in puzzle(9)) {
        solve_like_c(p, &desc, "")?;
    }

    #[test]
    fn solver_matches_with_magnets_there(
        ((p, desc), before) in puzzle(9)
            .prop_flat_map(|(p, desc)| (Just((p, desc)), some_magnets(p))),
    ) {
        solve_like_c(p, &desc, &before)?;
    }
}

#[test]
fn aux_is_used_like_in_c() {
    let p = Magnets::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let aux = aux.expect("generated with aux data");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::magnets(), &encode(p), &desc, 32);
    let solve = |aux: &str| {
        Magnets::solve(&state, &state, Some(aux))
            .map(|mv| encode_move::<Magnets>(&mv))
            .map_err(|e| e.message().to_owned())
    };
    // The right one, damaged ones, and one that is too short.
    for aux in [
        aux.clone(),
        aux.replace('+', "x"),
        aux.replace('-', "+"),
        aux[1..].to_owned(),
    ] {
        assert_eq!(solve(&aux), c.solve(Some(&aux)), "{aux}");
    }
}

// ---------------------------------------------------------------------
// Play

/// What the solver puts on each domino, with a square of it.
fn answers(p: Params, desc: &str) -> Vec<(Charge, (i32, i32))> {
    let state = start(p, desc);
    let Ok(Move(steps)) = Magnets::solve(&state, &state, None) else {
        return Vec::new();
    };
    let letters = desc.rsplit(',').next().unwrap_or_default().as_bytes();
    let first_halves = steps.into_iter().filter_map(|step| match step {
        MoveStep::Put(Square::Filled(charge), x, y)
            if matches!(letters[(y * p.w + x) as usize], b'L' | b'T') =>
        {
            Some((charge, (x, y)))
        }
        _ => None,
    });
    first_halves.collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The middle of a square, or of a number.
fn middle(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let at = |x: i32| (x + 1) * ts + ts / 8 + ts / 2;
    (at(x), at(y))
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;
const RELEASE: i32 = 6;
const UP: i32 = 0x209;
const DOWN: i32 = 0x20a;
const BACK: i32 = 0x20b;
const FORTH: i32 = 0x20c;
const SELECT: i32 = 0x20d;
const SELECT2: i32 = 0x20e;

/// The buttons that put something on an empty domino: a mouse button or a key, and
/// how often.
fn presses(charge: Charge, magnet: i32, neutral: i32) -> Vec<i32> {
    match charge {
        Charge::Positive => vec![magnet],
        Charge::Negative => vec![magnet; 2],
        Charge::Neutral => vec![neutral],
    }
}

fn clicks(ts: i32, (charge, at): (Charge, (i32, i32))) -> Vec<Step> {
    let presses = presses(charge, LEFT, RIGHT).into_iter();
    presses
        .map(|button| input(middle(ts, at), button))
        .collect()
}

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0x0800, 0x1000, 0x2000, 0x4000]);
    let base = prop_oneof![
        10 => UP..=FORTH,
        12 => prop::sample::select(vec![SELECT, SELECT2]),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x0d, 0x20, 0x2b, 0x2d, 0x31]),
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let answers = answers(p, desc);
    let (w, h) = (p.w, p.h);
    let button = || prop::sample::select(vec![LEFT, RIGHT]);
    let around = move || (-1..=w, -1..=h);
    let anywhere = move || (-ts..ts * (w + 3) + 2, -ts..ts * (h + 3) + 2);

    let click = (around(), button(), 1..4_usize)
        .prop_map(move |(at, button, times)| vec![input(middle(ts, at), button); times]);
    let press = (anywhere(), prop_oneof![1 => key(), 1 => button()])
        .prop_map(|(at, button)| vec![input(at, button)]);
    let keys = prop::collection::vec(key(), 1..5)
        .prop_map(|keys| keys.into_iter().map(|key| input((0, 0), key)).collect());
    let part = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if answers.is_empty() {
            return Vec::new();
        }
        let first = first.index(answers.len());
        let some = &answers[first..answers.len().min(first + count)];
        some.iter().flat_map(|&answer| clicks(ts, answer)).collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let kinds = vec!['+', '-', '.', '?', ' ', 'D', 'D'];
    let raw = (prop::sample::select(kinds), -2..=w + 1, -2..=h + 1)
        .prop_map(move |(kind, x, y)| one(format!("{kind}{x},{y}")));
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;;",
        ";S",
        ";",
        "SS",
        "S;S",
        "+",
        "+0",
        "+0,",
        "+0,0;",
        "+0,0;;",
        "+ 0, 0",
        "++0,0",
        "-+0,0",
        "+0 ,0",
        "+0,0x",
        "+0,0;D0,-1;D-1,0",
        "+0,0;+1,0;+2,0;+0,1;+1,1",
        ".0,0;S",
        "S;-0,0;",
        "D0,-1;D0,-1",
        "D-1,-1",
        "D0,0",
        "D99999999999,0",
        "+4294967296,0",
        "d0,-1",
        "X0,0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        16 => click,
        8 => press,
        12 => keys,
        1 => Just(vec![Step::Solve]),
        6 => part,
        6 => raw,
        3 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![puzzle(4), puzzle(8)],
            prop_oneof![2 => 1..=48_i32, 1 => 49..=200_i32, 3 => Just(32)],
        )
            .prop_flat_map(|((p, desc), ts)| {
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
    let ts = 32;
    for (_, &p) in Magnets::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let answers = answers(p, &desc);
            let mut clicked = pair(p, &desc, ts).expect("same start");
            for &answer in &answers {
                clicked.run(&clicks(ts, answer)).expect("same play");
            }
            assert_eq!(Magnets::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");
            // It stays won.
            clicked.run(&clicks(ts, answers[0])).expect("same play");
            assert_eq!(Magnets::status(&clicked.rust.cur), GameStatus::Won, "{p:?}");

            let mut typed = pair(p, &desc, ts).expect("same start");
            typed
                .run(&[input((0, 0), SELECT)])
                .expect("shows the cursor");
            let mut cursor = (0, 0);
            for &(charge, to) in &answers {
                let mut keys = Vec::new();
                for (from, to, back, forth) in
                    [(cursor.0, to.0, BACK, FORTH), (cursor.1, to.1, UP, DOWN)]
                {
                    let key = if to < from { back } else { forth };
                    keys.extend(vec![key; from.abs_diff(to) as usize]);
                }
                keys.extend(presses(charge, SELECT, SELECT2));
                let keys: Vec<_> = keys.into_iter().map(|key| input((0, 0), key)).collect();
                typed.run(&keys).expect("same keys");
                cursor = to;
            }
            assert_eq!(Magnets::status(&typed.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            (
                (-2..268_i32, -2..236_i32),
                prop_oneof![
                    2 => key(),
                    1 => prop::sample::select(vec![LEFT, RIGHT, LEFT + RELEASE]),
                ],
            ),
            0..60,
        ),
    ) {
        let mut c = CMidend::new(CGame::magnets(), &seed, true);
        let mut r = Midend::<Magnets>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        c.size(264, 232, false, 1.0);
        r.size(264, 232, false, 1.0);
        for ((x, y), button) in steps {
            r.process_key(x, y, Button::from_raw(button).expect("a button"));
            c.process_key(x, y, button);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            c_draws(32, &mut frame.calls);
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
        ["6", "5", "0", "0"],
        ["7", "4", "0", "1"],
        ["5", "6", "1", "1"],
        ["4", "4", "1", "0"],
        ["2", "2", "0", "0"],
        ["1", "8", "0", "0"],
        ["8", "1", "0", "0"],
        ["99999", "99999", "1", "0"],
        [" 5x", "6", "1", "0"],
        ["", "-1", "0", "1"],
    ] {
        let mut c = CMidend::new(CGame::magnets(), b"dialog", true);
        let mut r = Midend::<Magnets>::new(b"dialog", true, MidendOptions::default());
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
