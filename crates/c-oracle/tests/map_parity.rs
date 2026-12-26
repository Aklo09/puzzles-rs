//! Differential tests: the Rust `map` module against C's `map.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes at every
//!   difficulty, give C's description and aux data; mutated descriptions
//!   validate and look alike.
//! * The solver, on arbitrary maps and clues, which may contradict each other:
//!   the same move or the same error.
//! * Play: random scripts of drags with both buttons, arrow and select keys
//!   with modifiers, L, parts of the solution, solutions, raw moves and junk,
//!   on generated and on arbitrary puzzles, compared step by step by the shared
//!   driver (`common/mod.rs`).
//! * Draw traces up to 48 pixels a tile. Above, lines are wider than C's;
//!   picture sizes, cursor locations and drags are compared.
//! * Winning by drags and by keys, with the completion flash.
//! * The Custom dialog, and a won game with every setting of the preferences,
//!   through both mid-ends.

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
use puzzles_games::map::{Difficulty, Map, Move, Params, State, Step as MapStep};

/// C's colour for each of the port's: numbers, the cursor and
/// borders on coloured regions are drawn in that of the other borders (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 1, 1, 1, 1, 1];

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;
const ENTER: i32 = 0x20d;

fn encode(p: Params) -> String {
    Map::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Map::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Map::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Map>, TestCaseError> {
    Pair::with_c_colours(CGame::map(), &p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Map::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::map().presets());
    assert_eq!(rust.len(), 6);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs), so what follows
    /// the last one doesn't start with a digit.
    #[test]
    fn params_decode_encode_validate_match(
        s in "([0-9]{0,9}[xnd. +-]){0,4}[0-9]{0,9}(d?[a-z,:#][a-z0-9,:#]?)?",
        full: bool,
    ) {
        let c = CGame::map();
        let mut p = Map::default_params();
        Map::decode_params(&mut p, &s);
        prop_assert_eq!(Map::encode_params(&p, full), c.encode_params(&s, full), "{}", s);
        let rust = Map::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full), "{}", s);
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in -1..=6_i32,
        h in prop_oneof![4 => -1..=6_i32, 1 => 357_913_939..=357_913_942, 1 => Just(i32::MAX)],
        regions in prop_oneof![4 => -1..=37_i32, 1 => Just(i32::MAX)],
        with_regions: bool,
        full: bool,
    ) {
        for (w, h) in [(w, h), (h, w)] {
            let mut s = format!("{w}x{h}");
            if with_regions {
                let _ = write!(s, "n{regions}");
            }
            // Both read the string, as C stops at a minus sign inside it.
            let mut p = Map::default_params();
            Map::decode_params(&mut p, &s);
            let rust = Map::validate_params(&p, full).map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, CGame::map().validate_params(&s, full), "{}", s);
        }
    }
}

fn any_difficulty() -> impl Strategy<Value = Difficulty> {
    prop::sample::select(vec![
        Difficulty::Easy,
        Difficulty::Normal,
        Difficulty::Hard,
        Difficulty::Recurse,
    ])
}

/// Parameters that C generates puzzles for within a moment.
///
/// With fewer than 9 regions, or a lot for the size, C settles for an easier
/// puzzle if it doesn't find one. Otherwise it keeps looking, and small maps
/// hardly ever need the harder techniques.
fn generated_params(max: i32) -> impl Strategy<Value = Params> {
    (
        2..=max,
        2..=max,
        any::<prop::sample::Index>(),
        any_difficulty(),
    )
        .prop_filter("has room for five regions", |(w, h, ..)| w * h >= 5)
        .prop_map(|(w, h, index, difficulty)| {
            let regions = 5 + index.index((w * h - 4) as usize) as i32;
            let settles = regions < 9 || regions > 2 * w * h / 3;
            let hardest = if settles || (w.min(h) >= 8 && (14..=w * h / 2).contains(&regions)) {
                Difficulty::Recurse
            } else if w.min(h) >= 3 {
                Difficulty::Normal
            } else {
                Difficulty::Easy
            };
            Params {
                w,
                h,
                regions,
                difficulty: difficulty.min(hardest),
            }
        })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

/// Eight threads share the seeds, as the largest preset takes a while.
#[test]
fn presets_generate_c_descriptions() {
    let check = |first: usize| {
        for (_, &p) in Map::presets().presets() {
            for seed in (first..16).step_by(8) {
                let seed = format!("{seed}");
                let c = CGame::map().new_desc(&encode(p), seed.as_bytes(), true);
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
    fn random_params_generate_c_descriptions(p in generated_params(10), seed in seed()) {
        let c = CGame::map().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_puzzle(6),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        ch in prop::sample::select(vec![
            'a', 'b', 'c', 'y', 'z', 'A', '`', '{', '0', '3', '4', '/', ',', ' ', '\u{7f}',
        ]),
    ) {
        let mut desc = desc;
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            // Moves a border, which often leaves the number of regions.
            3 if at + 1 < desc.len() => {
                let mut bytes = desc.clone().into_bytes();
                if (b'a'..b'y').contains(&bytes[at]) && (b'b'..=b'y').contains(&bytes[at + 1]) {
                    bytes[at] += 1;
                    bytes[at + 1] -= 1;
                }
                desc = String::from_utf8(bytes).expect("ASCII");
            }
            _ => {}
        }
        let rust = Map::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::map().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            // The picture, also with the numbers.
            pair(p, &desc, 20)?.run(&[input(0, 0, i32::from(b'l'))])?;
        }
    }
}

/// The description of a map with a border between every two squares whose
/// labels differ, and the number of its regions.
fn map_desc(w: usize, h: usize, labels: &[u8]) -> (String, i32) {
    let above = (0..w * (h - 1)).map(|i| (i, i + w));
    let beside = (0..w - 1).flat_map(|x| (0..h).map(move |y| (y * w + x, y * w + x + 1)));
    let edges: Vec<_> = above.chain(beside).collect();

    let mut desc = String::new();
    let (mut run, mut last) = (1, false);
    let mut end_run = |mut run: u8| {
        while run > 25 {
            desc.push('z');
            run -= 25;
        }
        desc.push(char::from(b'a' - 1 + run));
    };
    for &(a, b) in &edges {
        let border = labels[a] != labels[b];
        if border != last {
            end_run(run);
            run = 0;
            last = border;
        }
        run += 1;
    }
    end_run(run);

    // Each square joins the lowest square it is connected to.
    let mut first: Vec<_> = (0..w * h).collect();
    for _ in 0..w * h {
        for &(a, b) in &edges {
            if labels[a] == labels[b] {
                let lowest = first[a].min(first[b]);
                (first[a], first[b]) = (lowest, lowest);
            }
        }
    }
    let regions = (0..w * h).filter(|&i| first[i] == i).count();
    (desc, regions as i32)
}

/// An arbitrary map with arbitrary clues. It can have fewer regions than
/// parameters allow, regions with holes, and clues that contradict each other.
fn arbitrary_puzzle(max: usize) -> impl Strategy<Value = (Params, String)> {
    (2..=max, 2..=max, 2..=6_u8, any_difficulty())
        .prop_flat_map(|(w, h, labels, difficulty)| {
            let labels = prop::collection::vec(0..labels, w * h);
            (Just((w, h, difficulty)), labels)
        })
        .prop_flat_map(|((w, h, difficulty), labels)| {
            let (borders, regions) = map_desc(w, h, &labels);
            let p = Params {
                w: w as i32,
                h: h as i32,
                regions,
                difficulty,
            };
            let clue = prop::sample::select(vec!['a', 'a', 'a', 'a', 'a', '0', '1', '2', '3']);
            let clues = prop::collection::vec(clue, regions as usize);
            clues.prop_map(move |clues| {
                let clues: String = clues.into_iter().collect();
                (p, format!("{borders},{clues}"))
            })
        })
}

fn any_puzzle(max: i32) -> impl Strategy<Value = (Params, String)> {
    let generated =
        (generated_params(max), seed()).prop_map(|(p, seed)| (p, rust_desc(p, &seed).0));
    prop_oneof![1 => arbitrary_puzzle(max as usize), 1 => generated]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn solver_matches((p, desc) in arbitrary_puzzle(6)) {
        let state = start(p, &desc);
        let rust = Map::solve(&state, &state, None)
            .map(|mv| encode_move::<Map>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::map(), &encode(p), &desc, 20).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

const fn input(x: i32, y: i32, button: i32) -> Step {
    Step::Input { x, y, button }
}

/// A drag with a button (as pressed) from one point to another.
fn drag(from: (i32, i32), to: (i32, i32), button: i32) -> Vec<Step> {
    vec![
        input(from.0, from.1, button),
        input(to.0, to.1, button + 3),
        input(to.0, to.1, button + 6),
    ]
}

/// The steps of a solution, if there is one.
fn solution(state: &State) -> Vec<String> {
    let Ok(Move(steps)) = Map::solve(state, state, None) else {
        return Vec::new();
    };
    let steps = steps.into_iter().skip(1);
    steps
        .map(|step| encode_move::<Map>(&Move(vec![step])))
        .collect()
}

/// Whether each region's colour is given.
fn given(desc: &str) -> Vec<bool> {
    let clues = desc.split_once(',').map_or("", |(_, clues)| clues);
    let mut given = Vec::new();
    for c in clues.bytes() {
        if c.is_ascii_digit() {
            given.push(true);
        } else {
            given.extend((b'a'..=c).map(|_| false));
        }
    }
    given
}

/// Button codes as the mid-end passes them on.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0x1000, 0x2000, 0x3000, 0x4000]);
    let base = prop_oneof![
        2 => 0x200..=0x208,
        10 => 0x209..=0x20c,
        8 => prop::sample::select(vec![0x20d, 0x20e]),
        2 => prop::sample::select(vec![0x08, 0x1b, 0x31, 0x4c, 0x6c]),
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
///
/// C asserts in Solve that no given region has another colour, which a move
/// from a file can do. A script has either such moves or Solve.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let n = p.regions;
    let solved = solution(&start(p, desc));
    let given = given(desc);
    any::<bool>().prop_flat_map(move |solves| {
        let point = (-2..ts * (p.w + 2) + 2, -2..ts * (p.h + 2) + 2);
        let one = |text: String| vec![Step::Execute(text)];
        let solve = (
            Just(solved.clone()),
            any::<prop::sample::Index>(),
            1..=n as usize,
        )
            .prop_map(move |(solved, first, count)| {
                let first = first.index(solved.len() + 1);
                let some = solved.iter().skip(first).take(count);
                some.flat_map(|text| one(text.clone())).collect()
            });
        let given = given.clone();
        let step = (
            prop::sample::select(vec!["", "", "p"]),
            prop::sample::select(vec!['C', '0', '1', '2', '3', '4', 'S', 'p', ' ']),
            prop::sample::select(vec![":", ":", ":", ":", ": ", ":+", ":0", "", " :"]),
            -1..=n,
        )
            .prop_map(move |(mark, colour, colon, region)| {
                let is_given = given.get(region as usize).is_some_and(|&given| given);
                if solves && is_given {
                    "S".to_owned()
                } else {
                    format!("{mark}{colour}{colon}{region}")
                }
            });
        let raw = (prop::collection::vec(step, 0..4), any::<bool>()).prop_map(
            move |(steps, trailing)| {
                let end = if trailing { ";" } else { "" };
                one(format!("{}{end}", steps.join(";")))
            },
        );
        let odd = prop::sample::select(vec![
            "", ";", "S", "pS", "S;", "S;;", "SS", "p", "C", "C:", "0:", ":0", "x", "p:0",
        ])
        .prop_map(move |text| one(text.to_owned()));
        let step = prop_oneof![
            16 => (point.clone(), point.clone(), prop::sample::select(vec![LEFT, LEFT, RIGHT]))
                .prop_map(|(from, to, button)| drag(from, to, button)),
            16 => (point, button()).prop_map(|((x, y), button)| vec![input(x, y, button)]),
            1 => Just(if solves { vec![Step::Solve] } else { one("S".to_owned()) }),
            3 => solve,
            3 => raw,
            1 => odd,
        ];
        prop::collection::vec(step, 0..40)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            any_puzzle(7),
            prop_oneof![1 => 1..=48_i32, 1 => Just(20)],
        )
            .prop_flat_map(|((p, desc), ts)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), steps)
            }),
    ) {
        pair(p, &desc, tilesize)?.run(&steps.concat())?;
    }
}

/// Above 48 pixels a tile lines are wider than C's, but the size of the
/// picture, where the cursor is and what drags do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params {
        w: 9,
        h: 7,
        regions: 14,
        difficulty: Difficulty::Easy,
    };
    let (desc, _) = rust_desc(p, b"2");
    let state = start(p, &desc);
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::map(), &encode(p), &desc, ts);
        let mut ui = Map::new_ui(None);
        assert_eq!(Map::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Map::new_drawstate(&state);
        Map::set_size(&mut ds, &p, ts);
        let step = ts as usize / 7;
        for y in (0..ts * (p.h + 2)).step_by(step) {
            for x in (0..ts * (p.w + 2)).step_by(step) {
                // Drags from here to the middle, back, and an arrow key.
                let middle = (ts * 5, ts * 4 + ts / 3);
                for (at, raw) in [
                    ((x, y), LEFT),
                    (middle, LEFT + 6),
                    (middle, RIGHT),
                    ((x, y), RIGHT + 6),
                    ((0, 0), 0x209 + (x + y) % 4),
                ] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Map::interpret_move(&state, &mut ui, &ds, at.0, at.1, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Map>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(at.0, at.1, raw), "{at:?} at {ts}");
                    let cursor = Map::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                }
            }
        }
    }
}

/// What a drag from one point to another does.
fn dropped(p: Params, state: &State, ts: i32, from: (i32, i32), to: (i32, i32)) -> Option<Move> {
    let mut ds = Map::new_drawstate(state);
    Map::set_size(&mut ds, &p, ts);
    let mut ui = Map::new_ui(None);
    let mut last = None;
    for ((x, y), raw) in [(from, LEFT), (to, LEFT + 6)] {
        let button = Button::from_raw(raw).expect("a button");
        last = match Map::interpret_move(state, &mut ui, &ds, x, y, button) {
            MoveResult::Move(mv) => Some(mv),
            _ => None,
        };
    }
    last
}

/// How to win: for each region without a colour, the square of a given region
/// with the colour it needs, and a square of its own.
type WinningDrags = Vec<((i32, i32), (i32, i32))>;

/// Finds [`WinningDrags`] in squares that no diagonal divides.
fn winning_drags(p: Params, desc: &str) -> WinningDrags {
    let ts = 20;
    let state = start(p, desc);
    let centre = |(x, y): (i32, i32)| (ts * (x + 1) + ts / 2, ts * (y + 1) + ts / 2);
    let squares = || (0..p.h).flat_map(|y| (0..p.w).map(move |x| (x, y)));

    // With every open region coloured, dropping nothing on one names it.
    let open: Vec<_> = (0..).zip(given(desc)).filter(|(_, given)| !given).collect();
    let filled = Move(
        open.iter()
            .map(|&(region, _)| MapStep::Colour(region, Some(0)))
            .collect(),
    );
    let filled = Map::execute_move(&mut GameCtx::new(), &state, &filled).expect("a legal move");
    let region_at = |x, y| match dropped(p, &filled, ts, (0, 0), (x, y))?.0[..] {
        [MapStep::Colour(region, None)] => Some(region),
        _ => None,
    };
    let own_square = |region| {
        squares().find(|&square| {
            let (x, y) = centre(square);
            [(0, 3), (0, -3), (3, 0), (-3, 0)]
                .iter()
                .all(|(dx, dy)| region_at(x + dx, y + dy) == Some(region))
        })
    };

    let Ok(Move(solution)) = Map::solve(&state, &state, None) else {
        panic!("{desc} has no solution");
    };
    let mut drags = Vec::new();
    for step in solution {
        let MapStep::Colour(region, Some(colour)) = step else {
            continue;
        };
        let to = own_square(region).expect("a square of its own");
        let wanted = Some(Move(vec![step]));
        let from = squares().find(|&square| {
            let (x, y) = centre(square);
            [(0, 3), (0, -3), (3, 0), (-3, 0)]
                .iter()
                .all(|(dx, dy)| dropped(p, &state, ts, (x + dx, y + dy), centre(to)) == wanted)
        });
        drags.push((from.unwrap_or_else(|| panic!("no source of {colour}")), to));
    }
    drags
}

/// The arrow keys from one square to another.
fn walk(from: (i32, i32), to: (i32, i32)) -> Vec<i32> {
    let steps = |from: i32, to: i32, back, forth| {
        let key = if to < from { back } else { forth };
        std::iter::repeat_n(key, from.abs_diff(to) as usize)
    };
    steps(from.0, to.0, 0x20b, 0x20c)
        .chain(steps(from.1, to.1, 0x209, 0x20a))
        .collect()
}

/// Drags with the mouse, and with the keyboard cursor: both end with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 20;
    for (_, &p) in Map::presets().presets().take(3) {
        for seed in 0..3 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let mut dragged = pair(p, &desc, ts).expect("same start");
            let mut typed = pair(p, &desc, ts).expect("same start");
            typed.run(&[input(0, 0, ENTER)]).expect("shows the cursor");
            let mut cursor = (0, 0);
            for (from, to) in winning_drags(p, &desc) {
                let centre = |(x, y)| (ts * (x + 1) + ts / 2, ts * (y + 1) + ts / 2);
                dragged
                    .run(&drag(centre(from), centre(to), LEFT))
                    .expect("same play");
                for next in [from, to] {
                    let keys = walk(cursor, next).into_iter().chain([ENTER]);
                    let keys: Vec<_> = keys.map(|key| input(0, 0, key)).collect();
                    typed.run(&keys).expect("same keys");
                    cursor = next;
                }
            }
            for pair in [dragged, typed] {
                assert_eq!(Map::status(&pair.rust.cur), GameStatus::Won, "{p:?}");
            }
        }
    }
}

/// Aux data is the solution. If a damaged save file has something else, C's
/// mid-end asserts, and the port solves the puzzle.
#[test]
fn aux_is_used_like_in_c() {
    let p = Map::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::map(), &encode(p), &desc, 20);
    let rust = |aux: Option<&str>| {
        Map::solve(&state, &state, aux)
            .map(|mv| encode_move::<Map>(&mv))
            .map_err(|e| e.message().to_owned())
    };
    let aux = aux.expect("generated with aux data");
    assert_eq!(rust(Some(&aux)), c.solve(Some(&aux)));
    assert_eq!(rust(None), c.solve(None));
    for damaged in ["x", "S;0:30", "S;4:0"] {
        assert_eq!(rust(Some(damaged)), rust(None), "{damaged}");
    }
}

// ---------------------------------------------------------------------
// The mid-end

/// Both mid-ends with a preferences file: what they save, play with marks, and
/// the flash after a win.
#[test]
fn preferences_match_c() {
    let p = Params {
        w: 10,
        h: 8,
        regions: 12,
        difficulty: Difficulty::Easy,
    };
    let (desc, _) = rust_desc(p, b"preferences");
    let id = format!("{}:{desc}", Map::encode_params(&p, false));
    let drags = winning_drags(p, &desc);
    for prefs in [
        "",
        "flash-type=cyclic\nstipple-style=large\n",
        "flash-type=each-white\nshow-numbers=true\n",
        "flash-type=all-white\nshow-numbers=false\nstipple-style=small\n",
        "flash-type=x\nshow-numbers=2\nstipple-style=\n",
    ] {
        let mut c = CMidend::new(CGame::map(), b"", true);
        let mut r = Midend::<Map>::new(b"", true, MidendOptions::default());
        let c_load = c.load_prefs(prefs.as_bytes());
        let r_load = r.load_prefs(&mut prefs.as_bytes());
        assert_eq!(r_load.map_err(|e| e.to_string()), c_load);
        c.game_id(&id).expect("a valid ID");
        r.game_id(&id).expect("a valid ID");
        c.new_game();
        r.new_game();
        c.size(1000, 1000, false, 1.0);
        r.size(1000, 1000, false, 1.0);
        let mut saved = Vec::new();
        r.save_prefs(&mut saved).expect("written to memory");
        assert_eq!(saved, c.save_prefs());

        let compare = |r: &mut Midend<Map>, c: &mut CMidend| {
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut common::CColours::new(&mut frame, C_COLOURS));
            assert_eq!(frame.to_string(), c.force_redraw(), "{prefs}");
        };
        let ts = c.tilesize();
        for button in [RIGHT, LEFT] {
            for &(from, to) in &drags {
                let centre = |(x, y)| (ts * (x + 1) + ts / 2, ts * (y + 1) + ts / 2);
                let ((x1, y1), (x2, y2)) = (centre(from), centre(to));
                for (x, y, raw) in [(x1, y1, button), (x2, y2, button + 3), (x2, y2, button + 6)] {
                    r.process_key(x, y, Button::from_raw(raw).expect("a button"));
                    c.process_key(x, y, raw);
                    compare(&mut r, &mut c);
                }
            }
        }
        assert!(r.wants_timer() && c.wants_timer(), "no flash");
        while c.wants_timer() {
            r.timer(0.04);
            c.timer(0.04);
            compare(&mut r, &mut c);
        }
        assert!(!r.wants_timer());
        let mut save = Vec::new();
        r.serialise(&mut save).expect("written to memory");
        assert_eq!(
            String::from_utf8_lossy(&save),
            String::from_utf8_lossy(&c.serialise())
        );
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["8", "10", "12", "0"],
        ["6", "4", "8", "2"],
        ["12", "9", "15", "3"],
        ["1", "8", "5", "0"],
        ["7", "0", "5", "1"],
        ["5", "5", "4", "1"],
        ["5", "5", "26", "1"],
        ["99999", "99999", "30", "0"],
        [" 5x", "+6", "9.5", "1"],
    ] {
        let mut c = CMidend::new(CGame::map(), b"dialog", true);
        let mut r = Midend::<Map>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let value = match &item.value {
                ConfigValue::String(v) => format!("string|{v}"),
                ConfigValue::Bool(b) => format!("bool|{}", u8::from(*b)),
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
                ConfigValue::String(s) => *s = v.to_owned(),
                ConfigValue::Bool(b) => *b = v == "1",
                ConfigValue::Choices { selected, .. } => *selected = v.parse().unwrap(),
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
