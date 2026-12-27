//! Differential tests: the Rust `bridges` module against C's `bridges.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes, give C's
//!   description and aux data; mutated descriptions validate alike.
//! * The solver, on arbitrary clues, most of which contradict each other: the
//!   same move or the same error.
//! * Play: random scripts of clicks, drags with both buttons and with the keys,
//!   digits, hints, parts of the solution, solutions, raw moves (which may make
//!   bridges cross or pass islands) and junk, on generated and on arbitrary
//!   puzzles, compared step by step by the shared driver (`common/mod.rs`).
//!   [`c_crosses`] makes the port's wider crosses on large tiles C's.
//! * Winning by drags and by keys, with the completion flash.
//! * The Custom dialog, and play with the preference, through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;
use std::sync::{Mutex, PoisonError};

use c_oracle::{CGame, CMidend, CSession};
use common::{Pair, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{DrawCall, RecordingDrawing};
use puzzles_core::game::{Game, GameCtx, GameStatus};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::bridges::{Bridges, Move, Params, State, Step as MoveStep};

/// C's palette index for each of the port's: crosses and numbers have C's
/// foreground (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 1, 1, 1, 1];

/// Makes the lines of crosses one pixel wide. The port's are wider than C's
/// above 48 pixels a tile.
fn c_crosses(calls: &mut [DrawCall]) {
    for call in calls {
        if let DrawCall::ThickLine {
            x1,
            y1,
            x2,
            y2,
            colour,
            ..
        } = *call
        {
            *call = DrawCall::Line {
                x1: x1 as i32,
                y1: y1 as i32,
                x2: x2 as i32,
                y2: y2 as i32,
                colour,
            };
        }
    }
}

/// C's verdict on a description, for one test at a time as in the other games.
fn c_validate_desc(p: Params, desc: &str) -> Result<(), String> {
    static LOCK: Mutex<()> = Mutex::new(());
    let _guard = LOCK.lock().unwrap_or_else(PoisonError::into_inner);
    CGame::bridges().validate_desc(&encode(p), desc)
}

fn encode(p: Params) -> String {
    Bridges::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Bridges::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Bridges::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Bridges>, TestCaseError> {
    Pair::with_c_calls(CGame::bridges(), &p, desc, tilesize, C_COLOURS, |calls| {
        c_crosses(calls);
    })
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Bridges::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::bridges().presets());
    assert_eq!(rust.len(), 9);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9})?(i-?[0-9]{0,9})?(e-?[0-9]{0,9})?(m[0-9]{0,3})?L?(d-?[0-9]{0,9})?[a-zL ,:]?",
        full: bool,
    ) {
        let c = CGame::bridges();
        let mut p = Bridges::default_params();
        Bridges::decode_params(&mut p, &s);
        prop_assert_eq!(Bridges::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Bridges::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in -1..=6_i32,
        h in prop_oneof![4 => -1..=6_i32, 1 => 715_827_880..=715_827_885, 1 => Just(i32::MAX)],
        islands in -1..=32_i32,
        expansion in prop_oneof![-1..=2, 98..=102_i32],
        max_bridges in -1..=6_i32,
        full: bool,
    ) {
        for (w, h) in [(w, h), (h, w)] {
            let s = format!("{w}x{h}i{islands}e{expansion}m{max_bridges}d1");
            // Both read the string, as C stops at a minus sign inside it.
            let mut p = Bridges::default_params();
            Bridges::decode_params(&mut p, &s);
            let rust = Bridges::validate_params(&p, full).map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, CGame::bridges().validate_params(&s, full), "{}", s);
        }
    }
}

/// Small grids hardly ever need more than the easy rules, and the generator
/// would look for one that does for a long time.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (
        (3..=max, 3..=max, 1..=4_i32, 0..=2_i32),
        (1..=30_i32, 0..=100_i32, any::<bool>()),
    )
        .prop_map(
            |((w, h, max_bridges, difficulty), (islands, expansion, allow_loops))| Params {
                w,
                h,
                max_bridges,
                islands: if difficulty > 0 { 30 } else { islands },
                expansion: if difficulty > 0 { 10 } else { expansion },
                allow_loops,
                difficulty: match (difficulty, max_bridges, allow_loops) {
                    _ if w.min(h) < 7 => 0,
                    // No such puzzle needs the medium rules, and few without
                    // loops need the hard ones.
                    (1, 1, true) => 2,
                    (2, 1, false) => 1,
                    _ => difficulty,
                },
            },
        )
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

/// Eight threads share the seeds, as the largest presets take a while.
#[test]
fn presets_generate_c_descriptions() {
    let check = |first: usize| {
        for (_, &p) in Bridges::presets().presets() {
            for seed in (first..40).step_by(8) {
                let seed = format!("{seed}");
                let c = CGame::bridges().new_desc(&encode(p), seed.as_bytes(), true);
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
    fn random_params_generate_c_descriptions(p in any_params(9), seed in seed()) {
        let c = CGame::bridges().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(6),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec![
            'a', 'b', 'f', 'z', 'A', 'G', 'H', 'S', '`', '{', '0', '1', '9', '/', ':', ' ', '\t',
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
        let rust = Bridges::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, c_validate_desc(p, &desc), "{}", desc);
        if valid {
            pair(p, &desc, 24)?;
        }
    }
}

/// Islands anywhere, but not next to each other, with any clues.
fn arbitrary_desc(p: Params) -> impl Strategy<Value = String> {
    let (w, n) = (p.w as usize, (p.w * p.h) as usize);
    let clue = prop_oneof![
        8 => Just(None),
        8 => prop::sample::select(vec!['1', '2', '3', '4']).prop_map(Some),
        1 => prop::sample::select(vec!['5', '6', '8', '9', 'A', 'C', 'G']).prop_map(Some),
    ];
    prop::collection::vec(clue, n).prop_map(move |mut clues| {
        // Two are always there.
        clues[0] = clues[0].or(Some('1'));
        clues[2] = clues[2].or(Some('1'));
        let mut desc = String::new();
        for i in 0..n {
            let touches =
                (i % w > 0 && clues[i - 1].is_some()) || (i >= w && clues[i - w].is_some());
            if touches {
                clues[i] = None;
            }
            desc.push(clues[i].unwrap_or('a'));
        }
        desc
    })
}

fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let generated = seed().prop_map(move |seed| rust_desc(p, &seed).0);
    prop_oneof![1 => arbitrary_desc(p), 2 => generated]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(9).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = start(p, &desc);
        let rust = Bridges::solve(&state, &state, None)
            .map(|mv| encode_move::<Bridges>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::bridges(), &encode(p), &desc, 24).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Column, row and clue of each island.
fn islands(p: Params, desc: &str) -> Vec<(i32, i32)> {
    let mut square = 0;
    let mut islands = Vec::new();
    for c in desc.chars() {
        if c.is_ascii_lowercase() {
            square += c as i32 - 'a' as i32 + 1;
        } else {
            islands.push((square % p.w, square / p.w));
            square += 1;
        }
    }
    islands
}

type Bridge = ((i32, i32), (i32, i32), i32);

/// The bridges of a solution, if there is one.
fn solution(p: Params, desc: &str) -> Option<Vec<Bridge>> {
    let state = start(p, desc);
    let Move(steps) = Bridges::solve(&state, &state, None).ok()?;
    let bridges = steps.into_iter().filter_map(|step| match step {
        MoveStep::Bridges(from, to, count) => Some((from, to, count)),
        _ => None,
    });
    Some(bridges.collect())
}

/// The middle of a square.
fn middle(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    (ts / 2 + x * ts + ts / 2, ts / 2 + y * ts + ts / 2)
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// A drag with the left (0) or the right (2) button.
fn drag(ts: i32, from: (i32, i32), to: (i32, i32), button: i32) -> Vec<Step> {
    let (from, to) = (middle(ts, from), middle(ts, to));
    vec![
        input(from, 0x200 + button),
        input(to, 0x203 + button),
        input(to, 0x206 + button),
    ]
}

/// Button codes as front ends send them: only keys have modifiers.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0x1000, 0x2000, 0x3000, 0x4000]);
    let keys: Vec<i32> = "hHgG0123456789abcdefABCDEF"
        .bytes()
        .map(i32::from)
        .collect();
    let key = prop_oneof![
        8 => 0x209..=0x20c,
        5 => prop::sample::select(vec![0x20d, 0x20e]),
        4 => prop::sample::select(keys),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x69, 0x0d]),
    ];
    prop_oneof![
        5 => 0x200..=0x208,
        18 => (key, mods).prop_map(|(key, mods)| key | mods),
    ]
}

/// Passes mouse buttons on as the mid-end does: only one is held at a time, and
/// it is the one that is dragged and released. Also releases it before an arrow
/// key with Ctrl or Shift. C would otherwise keep the end of the first drag, and
/// could make a move that it rejects.
fn like_midend(steps: impl IntoIterator<Item = Step>) -> Vec<Step> {
    let mut held = None;
    let mut out = Vec::new();
    for step in steps {
        let Step::Input { x, y, button } = step else {
            out.push(step);
            continue;
        };
        let starts_drag = matches!(
            button,
            0x200..=0x202 | 0x1209..=0x120c | 0x2209..=0x220c | 0x3209..=0x320c
        );
        if starts_drag {
            out.extend(held.take().map(|held| input((x, y), held + 6)));
        }
        let button = match button {
            0x200..=0x202 => *held.insert(button),
            0x203..=0x205 => match held {
                Some(held) => held + 3,
                None => continue,
            },
            0x206..=0x208 => match held.take() {
                Some(held) => held + 6,
                None => continue,
            },
            _ => button,
        };
        out.push(input((x, y), button));
    }
    out
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let islands = islands(p, desc);
    let bridges = solution(p, desc).unwrap_or_default();
    let one = |text: String| vec![Step::Execute(text)];
    let island = prop::sample::select(islands);

    let anywhere = (-2..ts * (p.w + 1) + 2, -2..ts * (p.h + 1) + 2, button())
        .prop_map(|(x, y, button)| vec![input((x, y), button)]);
    let drags = (
        island.clone(),
        prop::sample::select(vec![(-1, 0), (1, 0), (0, -1), (0, 1), (2, 1), (0, 0)]),
        prop::sample::select(vec![0, 0, 2]),
        // Not always released, or with another button.
        prop::sample::select(vec![3, 3, 3, 2, 1]),
    )
        .prop_map(move |((x, y), (dx, dy), button, count)| {
            let mut steps = drag(ts, (x, y), (x + dx, y + dy), button);
            steps.truncate(count);
            steps
        });
    let solve = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if bridges.is_empty() {
            return vec![Step::Solve];
        }
        let first = first.index(bridges.len());
        let bridges = &bridges[first..bridges.len().min(first + count)];
        let moves = bridges.iter().map(|&((x1, y1), (x2, y2), count)| {
            Step::Execute(format!("L{x1},{y1},{x2},{y2},{count}"))
        });
        moves.collect()
    });
    let raw = (island.clone(), island.clone(), any::<bool>(), -1..=5_i32).prop_map(
        move |((x1, y1), (x2, y2), rules_out, count)| {
            one(if rules_out {
                format!("N{x1},{y1},{x2},{y2}")
            } else {
                format!("L{x1},{y1},{x2},{y2},{count}")
            })
        },
    );
    let locks = island.prop_map(move |(x, y)| one(format!("M{x},{y}")));
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S;",
        "S;;",
        ";S",
        "SS",
        "S;S",
        "L",
        "L0,0",
        "L0,0,2,0",
        "L0,0,2,0,1",
        "L0,0,2,0,1;",
        "L 0, 0,+2,0,1",
        "L0 ,0,2,0,1",
        "L0,0,2,0,9",
        "L0,0,2,0,-1",
        "L0,0,0,0,1",
        "L0,0,2,2,1",
        "L-1,0,2,0,1",
        "L0,0,99,0,1",
        "N0,0,2,0",
        "N0,0,2,0,1",
        "N0,0,2",
        "N0,0,0,0",
        "M0,0",
        "M1,0",
        "M0,0,0",
        "M0",
        "M0,0;N0,0,2,0;S",
        "m0,0",
        "X",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        12 => anywhere,
        16 => drags,
        1 => Just(vec![Step::Solve]),
        4 => solve,
        5 => raw,
        3 => locks,
        3 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(4), 4 => any_params(8)],
            prop_oneof![1 => 1..=100_i32, 1 => Just(24)],
        )
            .prop_flat_map(|(p, ts)| (Just(p), any_desc(p), Just(ts)))
            .prop_flat_map(|(p, desc, ts)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), steps)
            }),
    ) {
        pair(p, &desc, tilesize)?.run(&like_midend(steps.concat()))?;
    }
}

/// Drags with the mouse, and Ctrl with an arrow key from each island: both end
/// with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 24;
    for (_, &p) in Bridges::presets().presets() {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let bridges = solution(p, &desc).expect("a solution");
            let mut dragged = pair(p, &desc, ts).expect("same start");
            for &(from, to, count) in &bridges {
                for _ in 0..count {
                    dragged.run(&drag(ts, from, to, 0)).expect("same play");
                }
            }
            assert_eq!(Bridges::status(&dragged.rust.cur), GameStatus::Won, "{p:?}");

            // Arrow keys can't reach every island directly, so the way there
            // starts with a digit now and then. Both sides have to agree.
            let mut typed = pair(p, &desc, ts).expect("same start");
            typed
                .run(&[input((0, 0), 0x20d)])
                .expect("shows the cursor");
            let mut left = bridges;
            let mut rng = RandomState::new(b"keys");
            for turn in 0..20_000 {
                let cursor =
                    Bridges::cursor_location(&typed.rust.ui, &typed.rust.ds, &typed.rust.cur, &p)
                        .expect("a cursor");
                let at = (cursor.x / ts, cursor.y / ts);
                if let Some(i) = left
                    .iter()
                    .position(|&(from, to, _)| from == at || to == at)
                {
                    let (from, to, count) = left.swap_remove(i);
                    let to = if from == at { to } else { from };
                    let key = match ((to.0 - at.0).signum(), (to.1 - at.1).signum()) {
                        (0, -1) => 0x209,
                        (0, _) => 0x20a,
                        (-1, _) => 0x20b,
                        _ => 0x20c,
                    };
                    let keys = vec![input((0, 0), 0x1000 | key); count as usize];
                    typed.run(&keys).expect("same keys");
                } else if left.is_empty() {
                    break;
                } else {
                    let key = if turn % 7 == 0 {
                        0x31 + rng.upto(8) as i32
                    } else {
                        0x209 + rng.upto(4) as i32
                    };
                    typed.run(&[input((0, 0), key)]).expect("same keys");
                }
            }
            assert_eq!(Bridges::status(&typed.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

/// Aux data is a move that solves the puzzle.
#[test]
fn aux_is_used_like_in_c() {
    let p = Bridges::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::bridges(), &encode(p), &desc, 24);
    let aux = aux.expect("generated with aux data");
    for aux in [
        None,
        Some(&*aux),
        Some(""),
        Some("S"),
        Some("x"),
        Some("S;M"),
    ] {
        let rust = Bridges::solve(&state, &state, aux)
            .map(|mv| encode_move::<Bridges>(&mv))
            .map_err(|e| e.message().to_owned());
        assert_eq!(rust, c.solve(aux), "{aux:?}");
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
            "show-hints=true\n",
            "show-hints=false\n",
            "show-hints=x\n",
        ]),
        seed in seed(),
        steps in prop::collection::vec((-2..200_i32, -2..200_i32, button()), 0..60),
    ) {
        let mut c = CMidend::new(CGame::bridges(), &seed, true);
        let mut r = Midend::<Bridges>::new(&seed, true, MidendOptions::default());
        let c_load = c.load_prefs(prefs.as_bytes());
        let r_load = r.load_prefs(&mut prefs.as_bytes()).map_err(|e| e.to_string());
        prop_assert_eq!(r_load, c_load);
        c.new_game();
        c.size(192, 192, false, 1.0);
        r.new_game();
        r.size(192, 192, false, 1.0);
        let mut saved = Vec::new();
        r.save_prefs(&mut saved).expect("written to memory");
        prop_assert_eq!(saved, c.save_prefs());

        let steps = steps.into_iter().map(|(x, y, button)| input((x, y), button));
        for step in like_midend(steps) {
            let Step::Input { x, y, button } = step else { continue };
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
        ["7", "7", "0", "1", "1", "5", "1"],
        ["9", "8", "1", "0", "2", "5", "0"],
        ["10", "7", "2", "1", "3", "5", "10"],
        ["3", "3", "0", "1", "0", "0", "0"],
        ["2", "8", "0", "1", "1", "5", "1"],
        ["7", "-1", "0", "1", "1", "5", "1"],
        ["65536", "65536", "0", "1", "1", "5", "1"],
        [" 7x", "+8", "0", "0", "1", "4", "2"],
    ] {
        let mut c = CMidend::new(CGame::bridges(), b"dialog", true);
        let mut r = Midend::<Bridges>::new(b"dialog", true, MidendOptions::default());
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
