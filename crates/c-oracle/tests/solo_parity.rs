//! Differential tests: the Rust `solo` module against C's `solo.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, some larger sizes, and random parameters,
//!   give C's description and solution; mutated descriptions validate alike.
//! * The solver, on generated puzzles, some with numbers changed or taken away: the same
//!   move or error. Not on Killer puzzles with wrong sums, as C aborts on some.
//! * Play: random scripts of clicks, all keys, parts of the solution, raw moves and junk,
//!   on these puzzles and on Killer puzzles with larger cages and wrong sums, compared step
//!   by step by the shared driver (`common/mod.rs`).
//! * Winning by typing and by the cursor keys, with the flash.
//! * Draw traces below 64 pixels a tile. From there on, some lines are wider than C's;
//!   the size, the cursor's place and what clicks do still match.
//! * The Custom dialog, the preference, and play, through both mid-ends.

use std::fmt::Write as _;

use crate::common::{CColours, Pair, Step, encode as encode_move};
use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{DrawCall, Drawing, RecordingDrawing};
use puzzles_core::dsf::{DisjointSets, MinDsf};
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::solo::{Difficulty, Move, Params, Solo, State, Symmetry};

fn encode(p: Params) -> String {
    Solo::encode_params(&p, true)
}

fn decode(id: &str) -> Params {
    let mut p = Solo::default_params();
    Solo::decode_params(&mut p, id);
    p
}

/// Rows, columns and numbers.
fn size(p: Params) -> i32 {
    p.columns * p.rows
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Solo::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Solo::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Solo>, TestCaseError> {
    Pair::with_c_calls(CGame::solo(), &p, desc, tilesize, C_COLOURS, c_calls)
}

/// C's colour for each of the port's: the lines around blocks and the sums of cages have
/// their own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 2, 8];

/// Leaves out the lines between squares, which C draws as part of the grid's first
/// rectangle.
fn c_calls(calls: &mut Vec<DrawCall>) {
    const GRID: usize = 2;
    // Only in a first frame, before any square, which are clipped.
    let is_start =
        |call: &DrawCall| !matches!(call, DrawCall::Clip { .. } | DrawCall::Update { .. });
    let start = calls.iter().take_while(|call| is_start(call)).count();
    let is_line =
        |call: &DrawCall| matches!(call, DrawCall::Rect { colour, .. } if *colour == GRID);
    let mut lines = (0..start).filter(|&i| is_line(&calls[i]));
    if let Some(grid) = lines.next() {
        calls.drain(grid + 1..start);
    }
}

const DIFFICULTIES: [Difficulty; 6] = [
    Difficulty::Trivial,
    Difficulty::Basic,
    Difficulty::Intermediate,
    Difficulty::Advanced,
    Difficulty::Extreme,
    Difficulty::Unreasonable,
];

const SYMMETRIES: [Symmetry; 8] = [
    Symmetry::None,
    Symmetry::Rotate2,
    Symmetry::Rotate4,
    Symmetry::Mirror2,
    Symmetry::Diagonal2,
    Symmetry::Mirror4,
    Symmetry::Diagonal4,
    Symmetry::Mirror8,
];

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Solo::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::solo().presets());
    assert_eq!(rust.len(), 16);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            "[0-9]{0,9}(x[0-9]{0,9})?[jxka]{0,3}(m[d]?[0-9]?|r[0-9]?|a)?(d[a-z]?)?[a-z ,:-]{0,3}",
            "[0-9]{1,2}(x[0-9]|j)x?k?(m8|md?[24]|r[24]|a)?(d[tbiaeu])?",
        ],
        full: bool,
    ) {
        let c = CGame::solo();
        let p = decode(&s);
        prop_assert_eq!(Solo::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Solo::validate_params(&p, full).map_err(|e| e.message().to_owned());
        // C accepts less than one row of blocks.
        if p.rows > 0 {
            prop_assert_eq!(rust, c.validate_params(&s, full));
        } else {
            prop_assert!(rust.is_err());
        }
    }
}

/// Whether puzzles are quickly found. Small ones are rarely hard, and some never.
fn is_quick(p: &Params) -> bool {
    let is_odd = !matches!(p.symmetry, Symmetry::None | Symmetry::Rotate2);
    if p.is_killer {
        (p.columns, p.rows) != (2, 1)
            && !(p.is_x && p.rows == 1 && p.difficulty > Difficulty::Trivial)
            && (p.difficulty <= Difficulty::Basic
                || (p.difficulty == Difficulty::Intermediate && !p.is_x))
    } else if size(*p) < 7 {
        p.difficulty == Difficulty::Trivial
            || (p.difficulty == Difficulty::Basic && (p.columns != 4 || !is_odd))
    } else {
        true
    }
}

/// Parameters for which puzzles are quickly found.
fn any_params() -> impl Strategy<Value = Params> {
    let shapes = vec![
        (2, 2),
        (2, 3),
        (3, 2),
        (2, 4),
        (4, 2),
        (3, 3),
        (3, 3),
        (2, 1),
        (3, 1),
        (4, 1),
        (5, 1),
        (6, 1),
        (7, 1),
        (9, 1),
    ];
    (
        prop::sample::select(shapes),
        prop::sample::select(SYMMETRIES.to_vec()),
        prop::sample::select(DIFFICULTIES.to_vec()),
        any::<bool>(),
        any::<bool>(),
    )
        .prop_map(
            |((columns, rows), symmetry, difficulty, is_x, is_killer)| Params {
                columns,
                rows,
                symmetry,
                difficulty,
                is_x: is_x && columns * rows > 3,
                is_killer,
            },
        )
        .prop_filter("quick", is_quick)
}

/// Parameters for which finding a puzzle takes a few milliseconds.
fn easy_params() -> impl Strategy<Value = Params> {
    any_params().prop_map(|mut p| {
        let most = if p.is_killer {
            Difficulty::Trivial
        } else {
            Difficulty::Intermediate
        };
        p.difficulty = p.difficulty.min(most);
        p
    })
}

/// Whether C has room for a description that is as long as this. It aborts otherwise,
/// which happens for small Killer puzzles.
fn has_room(p: Params, desc: &str) -> bool {
    let area = (size(p) * size(p)) as usize;
    let part = (area - 1) / 26 * area + area + 1;
    let parts = 1 + usize::from(p.rows == 1) + if p.is_killer { 2 } else { 0 };
    desc.len() < part * parts
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

fn check_generation(ids: &[&str], seeds: std::ops::Range<i32>) {
    for id in ids {
        for seed in seeds.clone() {
            let seed = seed.to_string();
            let c = CGame::solo().new_desc(id, seed.as_bytes(), true);
            assert_eq!(
                rust_desc(decode(id), seed.as_bytes()),
                c,
                "{id} seed {seed}"
            );
        }
    }
}

#[test]
fn presets_generate_c_descriptions() {
    let ids: Vec<_> = Solo::presets().presets().map(|(_, &p)| encode(p)).collect();
    let ids: Vec<_> = ids.iter().map(String::as_str).collect();
    check_generation(&ids, 0..12);
}

#[test]
fn large_sizes_generate_c_descriptions() {
    let ids = ["2x8da", "3x5de", "5x5dt", "13jdb", "4x4xdb"];
    check_generation(&ids, 0..1);
}

/// Hard puzzles that random parameters leave out, with seeds for which they are found
/// soon enough.
#[test]
fn hard_puzzles_generate_c_descriptions() {
    let ids = ["5jkda", "6jkdu", "7jkda", "2x3xkda", "3x3kdu", "9jkda"];
    check_generation(&ids, 1..4);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(250))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(), seed in seed()) {
        let rust = rust_desc(p, &seed);
        if has_room(p, &rust.0) {
            let c = CGame::solo().new_desc(&encode(p), &seed, true);
            prop_assert_eq!(rust, c, "{}", encode(p));
        }
    }
}

/// The two squares beside each line inside the grid, in the order of descriptions.
fn lines(size: i32) -> impl Iterator<Item = (usize, usize)> {
    let size = size as usize;
    let columns = (0..size).flat_map(move |y| (1..size).map(move |x| (y * size + x - 1, 1)));
    let rows = (0..size).flat_map(move |x| (1..size).map(move |y| ((y - 1) * size + x, size)));
    columns
        .chain(rows)
        .map(|(square, step)| (square, square + step))
}

/// Reads which squares belong together.
fn decode_blocks(size: i32, text: &str) -> MinDsf {
    let mut sets = MinDsf::new((size * size) as usize);
    let mut lines = lines(size);
    for c in text.bytes() {
        let run = if c == b'_' { 0 } else { c - b'`' };
        for (a, b) in lines.by_ref().take(run.into()) {
            sets.union(a, b);
        }
        lines.next();
    }
    sets
}

fn encode_blocks(size: i32, sets: &mut MinDsf) -> String {
    let mut text = String::new();
    let mut run = 0;
    let edges = lines(size).map(|(a, b)| !sets.same_set(a, b));
    for is_edge in edges.chain([true]) {
        if is_edge {
            text.push(char::from(if run == 0 { b'_' } else { b'`' + run }));
            run = 0;
        } else {
            run += 1;
        }
    }
    text
}

/// Writes numbers, 0 for none.
fn encode_numbers(numbers: &[i32]) -> String {
    let mut text = String::new();
    let mut run = 0;
    for &number in numbers {
        if number == 0 {
            run += 1;
            if run == 26 {
                text.push('z');
                run = 0;
            }
            continue;
        }
        if run > 0 {
            text.push(char::from(b'`' + run));
            run = 0;
        } else if !text.is_empty() {
            text.push('_');
        }
        let _ = write!(text, "{number}");
    }
    if run > 0 {
        text.push(char::from(b'`' + run));
    }
    text
}

fn decode_numbers(text: &str) -> Vec<i32> {
    let mut numbers = Vec::new();
    let mut digits = String::new();
    for c in text.chars().chain(['_']) {
        if c.is_ascii_digit() {
            digits.push(c);
            continue;
        }
        if !digits.is_empty() {
            numbers.push(digits.parse().expect("a number"));
            digits.clear();
        }
        if c != '_' {
            numbers.resize(numbers.len() + usize::from(c as u8 - b'`'), 0);
        }
    }
    numbers
}

/// The numbers of a solution, row by row.
fn numbers(aux: &str) -> Vec<i32> {
    let numbers = aux[1..].split(',');
    numbers.map(|n| n.parse().expect("a number")).collect()
}

/// A puzzle, and whether C's solver can be used without aborting.
type AnyPuzzle = (Params, String, bool);

/// A generated puzzle.
///
/// Sometimes numbers are changed. Cages are sometimes joined, and their sums changed.
fn any_puzzle() -> impl Strategy<Value = AnyPuzzle> {
    let index = any::<prop::sample::Index>;
    let changes = prop_oneof![
        1 => Just(Vec::new()),
        1 => prop::collection::vec((index(), 0..12), 1..5),
    ];
    let joins = prop_oneof![
        1 => Just(Vec::new()),
        1 => prop::collection::vec((index(), 2..=9_usize), 1..20),
    ];
    (easy_params(), seed(), changes, joins).prop_map(|(p, seed, changes, joins)| {
        let (desc, aux) = rust_desc(p, &seed);
        let size = size(p);
        let mut parts: Vec<_> = desc.split(',').map(str::to_owned).collect();
        if !p.is_killer {
            let mut grid = decode_numbers(&parts[0]);
            for (at, number) in changes {
                let at = at.index(grid.len());
                grid[at] = if number <= size { number } else { 0 };
            }
            parts[0] = encode_numbers(&grid);
            return (p, parts.join(","), true);
        }

        let is_changed = !changes.is_empty() || !joins.is_empty();
        let structure = parts.len() - 2;
        let mut cages = decode_blocks(size, &parts[structure]);
        let lines: Vec<_> = lines(size).collect();
        let area = (size * size) as usize;
        let firsts = |cages: &mut MinDsf| -> Vec<_> {
            (0..area).filter(|&s| cages.min_element(s) == s).collect()
        };
        for (at, most) in joins {
            let (a, b) = lines[at.index(lines.len())];
            let joined = cages.set_size(a) + cages.set_size(b);
            if joined <= most.min(size as usize) && firsts(&mut cages).len() > size as usize {
                cages.union(a, b);
            }
        }
        let mut sums = vec![0; area];
        for (square, number) in numbers(&aux.expect("a solution")).iter().enumerate() {
            sums[cages.min_element(square)] += number;
        }
        let firsts = firsts(&mut cages);
        for (at, change) in changes {
            let sum = &mut sums[firsts[at.index(firsts.len())]];
            *sum = (*sum + change - 5).max(1);
        }
        parts[structure] = encode_blocks(size, &mut cages);
        parts[structure + 1] = encode_numbers(&sums);
        (p, parts.join(","), !is_changed)
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc, _) in any_puzzle(),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in prop::sample::select(vec![
            "a", "b", "y", "z", "ya", "_", "a_", "0", "1", "_3", "9", "10", "_99", "_730", "_256",
            ",", ",a", "-1", " ", "A", "`", "{",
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
        let rust = Solo::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::solo().validate_desc(&encode(p), &desc), "{}", desc);
        // C aborts if a filled cage has no sum or several.
        if valid && !p.is_killer {
            pair(p, &desc, 32)?;
        } else if valid {
            // Whatever it is, the port can cope.
            let state = start(p, &desc);
            let _ = Solo::solve(&state, &state, None);
        }
    }

    /// Whatever the player put in the squares, only the puzzle counts.
    #[test]
    fn solver_matches((p, desc, can_solve) in any_puzzle(), first in 1..=2) {
        let original = start(p, &desc);
        if !can_solve {
            let _ = Solo::solve(&original, &original, None);
            return Ok(());
        }
        let mut c = CSession::new(CGame::solo(), &encode(p), &desc, 32);
        let text = format!("R0,0,{first}");
        let mv = Solo::decode_move(&original, &text).expect("a move");
        let current = Solo::execute_move(&mut GameCtx::new(), &original, &mv).expect("fits");
        prop_assert!(c.execute(&text));
        let rust = Solo::solve(&original, &current, None)
            .map(|mv| encode_move::<Solo>(&mv))
            .map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.solve(None), "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// The numbers that the solver finds, row by row, or none.
fn solution(p: Params, desc: &str) -> Vec<((i32, i32), i32)> {
    let state = start(p, desc);
    let Ok(Move::Solve(numbers)) = Solo::solve(&state, &state, None) else {
        return Vec::new();
    };
    let squares = (0..).map(|at: i32| (at % size(p), at / size(p)));
    squares.zip(numbers.into_iter().map(i32::from)).collect()
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The middle of a square, which can be outside the grid.
fn middle(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    let border = ts / 2;
    (border + x * ts + ts / 2, border + y * ts + ts / 2)
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;

fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let letters: Vec<i32> = "123456789012349mMxaAgGvV".bytes().map(i32::from).collect();
    let base = prop_oneof![
        8 => 0x209..=0x20c,
        6 => prop::sample::select(vec![0x20d, 0x20e]),
        12 => prop::sample::select(letters),
        2 => prop::sample::select(vec![0x08, 0x1b, 0x0d]),
        // Any button, pressed, dragged or let go.
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps((p, desc, can_solve): AnyPuzzle, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> {
    let solution = solution(p, &desc);
    let w = size(p);
    let mouse = || prop::sample::select(vec![LEFT, LEFT, RIGHT]);
    let square = move || (0..w, 0..w);
    let anywhere = move || (-ts..ts * (w + 2) + 2, -ts..ts * (w + 2) + 2);

    // Near the edges of squares.
    let near = (0..=w, 0..=w, -ts / 2..=ts / 2, -ts / 2..=ts / 2, mouse()).prop_map(
        move |(x, y, dx, dy, b)| {
            let border = ts / 2;
            vec![input((border + x * ts + dx, border + y * ts + dy), b)]
        },
    );
    let around =
        (-1..=w, -1..=w, mouse()).prop_map(move |(x, y, b)| vec![input(middle(ts, (x, y)), b)]);
    let digit = |n: i32| input((0, 0), if n < 10 { n + 0x30 } else { n + 0x57 });
    let typed = (square(), mouse(), prop::collection::vec(0..=w, 1..4)).prop_map(
        move |(at, b, numbers)| {
            let keys = numbers
                .into_iter()
                .flat_map(|n| [input(middle(ts, at), b), digit(n)]);
            keys.collect()
        },
    );
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let part = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if solution.is_empty() {
            return Vec::new();
        }
        let first = first.index(solution.len());
        let some = &solution[first..solution.len().min(first + count)];
        let place = |&((x, y), n): &((i32, i32), i32)| Step::Execute(format!("R{x},{y},{n}"));
        some.iter().map(place).collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let raw = (
        prop::sample::select(vec!['P', 'R']),
        -1..=w,
        -1..=w,
        -1..=w + 1,
    )
        .prop_map(move |(kind, x, y, n)| one(format!("{kind}{x},{y},{n}")));
    let numbers = prop::collection::vec(1..=w, (w * w - 1) as usize..=(w * w + 1) as usize)
        .prop_map(move |numbers| {
            let numbers: Vec<_> = numbers.iter().map(ToString::to_string).collect();
            one(format!("S{}", numbers.join(",")))
        });
    let odd = prop::sample::select(vec![
        "",
        "S",
        "S1",
        "S1,2,2,1",
        "S1,2,2,1;",
        "S1,2,3,4,3,4,1,2,2,1,4,3,4,3,2,1",
        "S1,2,3,4,3,4,1,2,2,1,4,3,4,3,2,1,9x",
        "S 1,2",
        "S257,2,2,1",
        "M",
        "Mx",
        "M;R0,0,1",
        "m",
        "R0,0,1x",
        "R 0, 1, 2",
        "R0 ,1,2",
        "R+0,1,2",
        "R0,1",
        "P0,1",
        "P0,0,0",
        "R0,0,0",
        "R0,0,-1",
        "R0,0,257",
        "P0,0,64",
        "P0,0,4294967297",
        "X0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        10 => near,
        4 => around,
        14 => typed,
        20 => press,
        1 => Just(if can_solve { vec![Step::Solve] } else { Vec::new() }),
        4 => part,
        6 => raw,
        1 => numbers,
        3 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(800))]

    #[test]
    fn play_matches(
        ((p, desc, _), tilesize, steps) in (
            any_puzzle(),
            // C asserts that pencil marks fit, which they don't in a few pixels.
            prop_oneof![1 => 10..=63_i32, 1 => Just(48), 1 => Just(63)],
        )
            .prop_flat_map(|(puzzle, ts)| (Just(puzzle.clone()), Just(ts), steps(puzzle, ts))),
    ) {
        pair(p, &desc, tilesize)?.run(&steps.concat())?;
    }
}

/// Typing all numbers ends with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 48;
    for id in [
        "2x2", "2x3db", "3x3", "3x3xdb", "3x3ka", "9jdb", "9jxk", "3x4db", "4x4db",
    ] {
        let p = decode(id);
        for seed in 0..2 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let is_won = |pair: &Pair<Solo>| Solo::status(&pair.rust.cur) == GameStatus::Won;

            let mut typed = pair(p, &desc, ts).expect("same start");
            let mut moved = pair(p, &desc, ts).expect("same start");
            moved
                .run(&[input((0, 0), 0x20a)])
                .expect("shows the cursor");
            moved.run(&[input((0, 0), 0x209)]).expect("goes back up");
            let mut cursor = (0, 0);
            for (to, number) in solution(p, &desc) {
                let key = if number < 10 {
                    number + 0x30
                } else {
                    number + 0x57
                };
                let (x, y) = middle(ts, to);
                let steps = [input((x, y), LEFT), input((0, 0), key)];
                typed.run(&steps).expect("same play");

                let mut keys = Vec::new();
                for (from, to, back, forth) in [
                    (cursor.0, to.0, 0x20b, 0x20c),
                    (cursor.1, to.1, 0x209, 0x20a),
                ] {
                    let arrow = if to < from { back } else { forth };
                    keys.extend(vec![input((0, 0), arrow); from.abs_diff(to) as usize]);
                }
                keys.push(input((0, 0), key));
                moved.run(&keys).expect("same keys");
                cursor = to;
            }
            assert!(is_won(&moved), "{p:?}");
            // It stays won.
            let clear = Step::Execute("P0,0,0".to_owned());
            moved.run(&[clear]).expect("same play");
            assert!(is_won(&moved), "{p:?}");
        }
    }
}

/// From 64 pixels a tile some lines are wider than C's, but the size of the picture,
/// where the cursor is and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = decode("2x2k");
    let (desc, aux) = rust_desc(p, b"large");
    let mut state = start(p, &desc);
    let solve = Solo::decode_move(&state, &aux.expect("a solution")).expect("a move");
    state = Solo::execute_move(&mut GameCtx::new(), &state, &solve).expect("fits");
    for ts in [64, 72, 96, 144] {
        let mut c = CSession::new(CGame::solo(), &encode(p), &desc, ts);
        assert!(c.execute(&encode_move::<Solo>(&solve)));
        let mut ui = Solo::new_ui(None);
        assert_eq!(Solo::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Solo::new_drawstate(&state);
        Solo::set_size(&mut ds, &p, ts);
        let mut frame = RecordingDrawing::default();
        let mut dr = Drawing::new(&mut frame);
        Solo::redraw(&mut dr, &mut ds, None, &state, 0, &ui, 0.0, 0.0);
        let step = ts as usize / 11;
        for y in (0..ts * (size(p) + 2)).step_by(step) {
            for x in (0..ts * (size(p) + 2)).step_by(step) {
                for raw in [LEFT, 0x209 + (x + y) % 4, RIGHT, 0x20d, LEFT] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Solo::interpret_move(&state, &mut ui, &ds, x, y, button) {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Solo>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Solo::cursor_location(&ui, &ds, &state, &p);
                    assert_eq!(cursor.map(|r| (r.x, r.y, r.w, r.h)), c.cursor());
                }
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
        id in prop::sample::select(vec!["3x3", "2x3x", "2x2k", "5jk", "4x4"]),
        seed_id in 0..1000,
        steps in prop::collection::vec(
            ((-2..340_i32, -2..340_i32), prop_oneof![key(), Just(LEFT), Just(RIGHT)]),
            0..60,
        ),
        keeps_highlight: bool,
    ) {
        let mut c = CMidend::new(CGame::solo(), b"play", true);
        let mut r = Midend::<Solo>::new(b"play", true, MidendOptions::default());
        let id = format!("{id}#{seed_id}");
        prop_assert_eq!(c.game_id(&id), Ok(()));
        r.game_id(&id).expect("a valid ID");
        c.new_game();
        r.new_game();
        c.size(340, 340, false, 1.0);
        r.size(340, 340, false, 1.0);

        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        let mut values = Vec::new();
        for item in &mut config {
            if let ConfigValue::Bool(value) = &mut item.value {
                *value = keeps_highlight;
            }
            values.push(match &item.value {
                ConfigValue::Bool(value) => usize::from(*value).to_string(),
                ConfigValue::Choices { selected, .. } => selected.to_string(),
                ConfigValue::String(_) => unreachable!("no text"),
            });
        }
        r.set_config(ConfigKind::Prefs, &config).expect("accepted");
        let values: Vec<&str> = values.iter().map(String::as_str).collect();
        prop_assert_eq!(c.set_config(PREFS, &values), Ok(()));

        for ((x, y), button) in steps {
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
    // Columns, rows, X, jigsaw, Killer, symmetry, difficulty.
    for values in [
        ["2", "2", "0", "0", "0", "0", "0"],
        ["3", "3", "1", "0", "0", "3", "1"],
        ["3", "3", "0", "1", "0", "1", "2"],
        ["2", "2", "0", "0", "1", "7", "0"],
        ["5", "1", "0", "1", "1", "0", "0"],
        ["5", "1", "0", "0", "0", "6", "0"],
        ["1", "9", "0", "1", "0", "0", "0"],
        ["1", "9", "0", "0", "0", "0", "0"],
        ["4", "4", "0", "0", "1", "0", "0"],
        ["3", "1", "1", "0", "0", "0", "0"],
        ["256", "1", "0", "1", "0", "0", "0"],
        ["99999", "99999", "0", "1", "0", "0", "0"],
        ["6", "6", "0", "0", "0", "0", "5"],
        [" 3x", "2", "0", "0", "0", "2", "0"],
        ["", "3", "0", "0", "0", "0", "0"],
        ["-3", "2", "0", "0", "0", "0", "0"],
    ] {
        let mut c = CMidend::new(CGame::solo(), b"dialog", true);
        let mut r = Midend::<Solo>::new(b"dialog", true, MidendOptions::default());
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
