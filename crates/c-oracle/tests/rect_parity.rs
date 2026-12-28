//! Differential tests: the Rust `rect` module against C's `rect.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings, with every kind of expansion factor that C reads and writes.
//! * Generation: every preset over many seeds, and random sizes with and without
//!   an expansion factor and one solution, give C's description and aux data;
//!   mutated descriptions validate alike.
//! * The solver, on generated puzzles with some numbers changed and on arbitrary
//!   ones: the same move.
//! * Play: random scripts of clicks and drags with both buttons, the cursor keys
//!   with modifiers, Escape, parts of the solution, raw moves and junk, on
//!   generated and on arbitrary puzzles, compared step by step by the shared
//!   driver (`common/mod.rs`). The port's own colour is turned back into C's, and
//!   its wider lines on large tiles are made thin again.
//! * Which corner, edge or square each pixel belongs to, at many tile sizes.
//! * Winning by drags and by keys, with the completion flash.
//! * The Custom dialog, and play, through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{CColours, Pair, Step, encode as encode_move, standard_g};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::{DrawCall, RecordingDrawing};
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::rect::{Col, Move, Params, Rectangles, State};

fn encode(p: Params) -> String {
    Rectangles::encode_params(&p, true)
}

fn decode(s: &str) -> Params {
    let mut p = Rectangles::default_params();
    Rectangles::decode_params(&mut p, s);
    p
}

fn rust_desc(p: Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Rectangles::new_desc(&p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

fn start(p: Params, desc: &str) -> State {
    Rectangles::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Rectangles>, TestCaseError> {
    let c_calls = move |calls: &mut Vec<DrawCall>| c_draws(tilesize, calls);
    Pair::with_c_calls(CGame::rect(), &p, desc, tilesize, C_COLOURS, c_calls)
}

/// C's colour for each of the port's: the cursor on finished rectangles has its
/// own.
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 7];

/// Turns the port's calls, already in C's colours, into C's. Lines and the
/// grid's lines are thinner in C, and it leaves out some squares.
fn c_draws(ts: i32, calls: &mut Vec<DrawCall>) {
    make_thin(ts, calls);
    leave_out_cleared(calls);
}

/// Makes the frame and the lines three pixels wide, and the grid's lines one.
fn make_thin(ts: i32, calls: &mut [DrawCall]) {
    let reach = if ts < 32 { 1 } else { ts / 16 };
    // The square that is being drawn.
    let mut origin = None;
    for call in calls {
        let DrawCall::Rect { x, y, w, h, colour } = call else {
            continue;
        };
        let colour = *colour;
        if colour == Col::Grid as usize {
            origin = Some((*x, *y));
        } else if let Some(origin) = origin {
            for (at, length, origin) in [(x, w, origin.0), (y, h, origin.1)] {
                if colour != Col::Line as usize
                    && colour != Col::Drag as usize
                    && colour != Col::Erase as usize
                {
                    assert_eq!(*length, ts - (ts + 47) / 48);
                    (*at, *length) = (origin + 1, ts - 1);
                } else if *length != ts + 1 {
                    assert_eq!(*length, reach + 1);
                    if *at != origin {
                        assert_eq!(*at, origin + ts - reach);
                        *at = origin + ts - 1;
                    }
                    *length = 2;
                }
            }
        } else if colour == Col::Line as usize {
            for (at, length) in [(x, w), (y, h)] {
                *at += reach - 1;
                *length -= 2 * (reach - 1);
            }
        }
    }
}

/// Leaves out of a first frame the squares that C takes for drawn: unfinished
/// ones without the cursor whose edges and corners all have the colour for
/// clearing lines.
fn leave_out_cleared(calls: &mut Vec<DrawCall>) {
    // The frame comes first, after what the mid-end draws.
    let mut first = calls.iter().take(4);
    if !first.any(|call| matches!(call, DrawCall::Update { x: 0, y: 0, .. })) {
        return;
    }
    let count = |square: &[DrawCall], wanted: Col| {
        let has_colour = |call: &&DrawCall| match call {
            DrawCall::Rect { colour, .. } => *colour == wanted as usize,
            _ => false,
        };
        square.iter().filter(has_colour).count()
    };
    let mut kept: Vec<DrawCall> = Vec::new();
    let mut square: Vec<DrawCall> = Vec::new();
    for call in calls.drain(..) {
        let is_end = matches!(call, DrawCall::Update { .. });
        square.push(call);
        if is_end {
            if count(&square, Col::Erase) == 8 && count(&square, Col::Background) == 1 {
                square.clear();
            }
            kept.append(&mut square);
        }
    }
    kept.append(&mut square);
    *calls = kept;
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Rectangles::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::rect().presets());
    assert_eq!(rust.len(), 7);
}

/// C's encoding, with the expansion factor written as the C standard says.
fn c_encode_params(s: &str, full: bool) -> String {
    let c = CGame::rect().encode_params(s, full);
    let Some((size, factor)) = c.split_once('e') else {
        return c;
    };
    // An `a` after it allows several solutions.
    let (factor, end) = match factor.strip_suffix('a') {
        Some(factor) => (factor, "a"),
        None => (factor, ""),
    };
    format!("{size}e{}{end}", standard_g(factor))
}

fn params_match(s: &str, full: bool) -> Result<(), TestCaseError> {
    let c = CGame::rect();
    let p = decode(s);
    prop_assert_eq!(
        Rectangles::encode_params(&p, full),
        c_encode_params(s, full),
        "{}",
        s
    );
    let rust = Rectangles::validate_params(&p, full).map_err(|e| e.message().to_owned());
    prop_assert_eq!(rust, c.validate_params(s, full), "{}", s);
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    // No `x` after `e`: C would read a hexadecimal number there, which
    // `parse::atof` leaves out.
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9})?(e[ +-]?[0-9.]{0,8}(e[+-]?[0-9]{0,2})?)?a?[a-w ,:]{0,2}",
        full: bool,
    ) {
        params_match(&s, full)?;
    }

    /// Any `float`, as C writes it.
    #[test]
    fn expansion_factors_match(bits: u32, digits in 1..12_usize) {
        let expansion = f32::from_bits(bits);
        // Rust writes these in other ways than C reads.
        prop_assume!(expansion.is_finite());
        params_match(&format!("7x7e{expansion:e}"), true)?;
        params_match(&format!("7x7e{expansion:.digits$e}a"), true)?;
        params_match(&format!("7x7e{:.digits$}a", expansion % 100.0), true)?;
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in prop_oneof![-2..=5_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
        h in prop_oneof![-2..=5_i32, 46_335..=46_345_i32, i32::MAX - 2..=i32::MAX],
    ) {
        params_match(&format!("{w}x{h}"), true)?;
    }
}

#[test]
fn odd_expansion_factors_match() {
    for s in [
        "7x7einf",
        "7x7einfa",
        "7x7e-inf",
        "7x7enan",
        "7x7e-0",
        "7x7e.",
        "7x7e.a",
        "7x7e1.2.3a",
        "7x7e1e3a",
        "7x7e1e+06",
        "7x7e999999.5",
        "7x7e0.0001",
        "7x7e0.00001a",
        "7e.5",
        "7e.5a",
        "7ea",
        "7x7e",
        "7x7e1e99",
        "7x7e1e-99",
        "7x7e0.1",
        "7x7e16777217",
        // Ties at the sixth digit: rounded down to an even one, and up.
        "7x7e2605005",
        "7x7e2605005a",
        "7x7e-1000005",
        "7x7e2605015",
    ] {
        params_match(s, true).expect(s);
        params_match(s, false).expect(s);
    }
}

fn any_expansion() -> impl Strategy<Value = f32> {
    prop_oneof![
        4 => Just(0.0),
        2 => prop::sample::select(vec![0.1, 0.25, 0.5, 1.0, 1.5, 2.0, 1000.0, 1e30, f32::INFINITY]),
        2 => 0.0..=3.0_f32,
    ]
}

/// Sizes up to `max`, as C reads them back from their encoding, which rounds the
/// expansion factor.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max, any_expansion(), any::<bool>())
        .prop_filter("too small", |&(w, h, ..)| w * h > 1)
        .prop_map(|(w, h, expansion, is_unique)| {
            decode(&encode(Params {
                w,
                h,
                // C runs out of memory.
                expansion: if w == 1 || h == 1 { 0.0 } else { expansion },
                is_unique,
            }))
        })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Rectangles::presets().presets() {
        let seeds = if p.w <= 13 { 40 } else { 10 };
        for seed in 0..seeds {
            let seed = format!("{seed}");
            let c = CGame::rect().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = rust_desc(p, seed.as_bytes());
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(3000))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in prop_oneof![any_params(5), any_params(14)],
        seed in seed(),
    ) {
        let c = CGame::rect().new_desc(&encode(p), &seed, true);
        prop_assert_eq!(rust_desc(p, &seed), c, "{}", encode(p));
    }
}

/// Where C runs out of memory.
#[test]
fn narrow_grids_can_be_stretched() {
    for (w, h) in [(1, 9), (9, 1), (1, 2)] {
        for expansion in [0.5, 3.0, f32::INFINITY, f32::NAN] {
            let p = Params {
                w,
                h,
                expansion,
                is_unique: true,
            };
            let (desc, aux) = rust_desc(p, b"narrow");
            assert_eq!(
                CGame::rect().validate_desc(&format!("{w}x{h}"), &desc),
                Ok(())
            );
            // C's solver finds the solution.
            let c = CSession::new(CGame::rect(), &format!("{w}x{h}"), &desc, 24).solve(None);
            assert_eq!(aux, c.ok(), "{w}x{h}e{expansion}");
        }
    }
}

/// Whether the port reads a description's numbers as C does here: on Windows,
/// C's `atoi` clamps those too large for an `int`, while the port truncates them,
/// as C does on Linux and macOS.
fn c_reads_alike(desc: &str) -> bool {
    let mut numbers = desc
        .split(|c: char| !c.is_ascii_digit())
        .filter(|number| !number.is_empty());
    !cfg!(windows) || numbers.all(|number| number.parse::<i32>().is_ok())
}

/// Any numbers anywhere, some of them too large for any rectangle.
fn arbitrary_desc(p: Params) -> impl Strategy<Value = String> {
    let mut large = vec![99_999, 2_147_483_648, 4_294_967_295, 4_294_967_296];
    large.retain(|number: &u64| c_reads_alike(&number.to_string()));
    let square = prop_oneof![
        60 => Just(None),
        20 => (1..=12_u64).prop_map(Some),
        1 => prop::sample::select(large).prop_map(Some),
    ];
    prop::collection::vec(square, (p.w * p.h) as usize).prop_map(|squares| {
        let mut desc = String::new();
        for square in squares {
            match square {
                Some(number) => {
                    let _ = write!(desc, "_{number}");
                }
                None => desc.push('a'),
            }
        }
        desc
    })
}

/// A generated puzzle, sometimes with another number somewhere.
fn altered_desc(p: Params) -> impl Strategy<Value = String> {
    let change = prop::option::of((any::<prop::sample::Index>(), 1..=9_u8));
    (seed(), change).prop_map(move |(seed, change)| {
        let mut desc = rust_desc(p, &seed).0;
        if let Some((at, digit)) = change {
            let digits: Vec<_> = desc.match_indices(|c: char| c.is_ascii_digit()).collect();
            let at = digits[at.index(digits.len())].0;
            desc.replace_range(at..=at, &digit.to_string());
        }
        desc
    })
}

/// Whether C can solve a puzzle: it needs a number, or it reads through a null
/// pointer.
fn c_can_solve(state: &State) -> bool {
    let text = Rectangles::text_format(state).expect("always");
    text.contains(|c: char| c.is_ascii_digit())
}

fn any_desc(p: Params) -> impl Strategy<Value = String> {
    prop_oneof![1 => arbitrary_desc(p), 2 => altered_desc(p)]
}

/// Text to put into a description.
fn inserted_text() -> impl Strategy<Value = &'static str> {
    let mut texts = vec![
        "a",
        "_",
        "z",
        "0",
        "1",
        "_0",
        "a0",
        "99999999999",
        "A",
        "`",
        "{",
        " ",
        "-1",
        ",",
        "é",
    ];
    texts.retain(|text| c_reads_alike(text));
    prop::sample::select(texts)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in prop_oneof![any_params(5), any_params(12)]
            .prop_flat_map(|p| (Just(p), any_desc(p))),
        cut in any::<prop::sample::Index>(),
        edit in 0..5_u8,
        text in inserted_text(),
    ) {
        let mut desc = desc;
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 | 2 => desc.insert_str(at, text),
            3 if at < desc.len() => desc.replace_range(at..=at, text),
            _ => {}
        }
        // The edit can join two numbers into one that is too large.
        prop_assume!(c_reads_alike(&desc));
        let rust = Rectangles::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::rect().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 24)?;
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4000))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(10).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = start(p, &desc);
        let rust = Rectangles::solve(&state, &state, None)
            .map(|mv| encode_move::<Rectangles>(&mv))
            .map_err(|e| e.message().to_owned());
        if !c_can_solve(&state) {
            let count = (p.w - 1) * p.h + (p.h - 1) * p.w;
            prop_assert_eq!(rust, Ok(format!("S{}", "0".repeat(count as usize))));
            return Ok(());
        }
        let c = CSession::new(CGame::rect(), &encode(p), &desc, 24).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

#[test]
fn aux_is_used_like_in_c() {
    let p = Rectangles::default_params();
    let (desc, aux) = rust_desc(p, b"aux");
    let aux = aux.expect("generated with aux data");
    let state = start(p, &desc);
    let mut c = CSession::new(CGame::rect(), &encode(p), &desc, 24);
    let solve = |aux| {
        Rectangles::solve(&state, &state, Some(aux))
            .map(|mv| encode_move::<Rectangles>(&mv))
            .map_err(|e| e.message().to_owned())
    };
    assert_eq!(solve(&aux), c.solve(Some(&aux)));
    // The solver finds the same.
    assert_eq!(solve(&aux), c.solve(None));
    // C would return it as the move.
    assert_eq!(solve("x"), c.solve(None));
}

// ---------------------------------------------------------------------
// Play

/// The outlines of the solution, as `(x, y, w, h)`.
fn solution(p: Params, desc: &str) -> Vec<(i32, i32, i32, i32)> {
    let state = start(p, desc);
    let Ok(Move::Solve(edges)) = Rectangles::solve(&state, &state, None) else {
        return Vec::new();
    };
    let text = encode_move::<Rectangles>(&Move::Solve(edges));
    let bits = &text.as_bytes()[1..];
    let (w, h) = (p.w, p.h);
    let before = |x: i32, y: i32| x == w || bits[(y * (w - 1) + x - 1) as usize] == b'1';
    let above = |x: i32, y: i32| y == h || bits[((w - 1) * h + (y - 1) * w + x) as usize] == b'1';
    let mut blocks = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let is_corner = (x == 0 || before(x, y)) && (y == 0 || above(x, y));
            if is_corner {
                let bw = (x + 1..=w).find(|&x| before(x, y)).expect("an end") - x;
                let bh = (y + 1..=h).find(|&y| above(x, y)).expect("an end") - y;
                blocks.push((x, y, bw, bh));
            }
        }
    }
    blocks
}

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The pixel at a point given in halves of a square.
fn pixel(ts: i32, (x, y): (i32, i32)) -> (i32, i32) {
    (ts * 3 / 4 + x * ts / 2, ts * 3 / 4 + y * ts / 2)
}

const LEFT: i32 = 0x200;
const RIGHT: i32 = 0x202;
/// From a button's press to its drag and its release.
const DRAG: i32 = 3;
const RELEASE: i32 = 6;

fn drag(from: (i32, i32), to: (i32, i32), button: i32) -> Vec<Step> {
    vec![
        input(from, button),
        input(to, button + DRAG),
        input(to, button + RELEASE),
    ]
}

fn mouse() -> impl Strategy<Value = i32> {
    prop::sample::select(vec![LEFT, LEFT, RIGHT, LEFT | 0x0800, RIGHT | 0x1000])
}

/// Keys, and parts of drags. A release after a rectangle was started with the
/// keyboard aborts C; see `play`.
fn key() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0x1000, 0x2000, 0x3000, 0x4000]);
    let base = prop_oneof![
        12 => 0x209..=0x20c,
        8 => prop::sample::select(vec![0x20d, 0x20e]),
        2 => prop::sample::select(vec![0x08, 0x1b, 0x0d, 0x31, 0x61]),
        2 => 0x200..=0x208,
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let blocks = solution(p, desc);
    let (w, h) = (p.w, p.h);
    let anywhere = move || (-ts..ts * (w + 2) + 2, -ts..ts * (h + 2) + 2);
    // Corners, edges and middles of squares, also just outside the grid.
    let point = move || (-1..=2 * w + 1, -1..=2 * h + 1).prop_map(move |at| pixel(ts, at));

    let click = (point(), mouse())
        .prop_map(|(at, button)| vec![input(at, button), input(at, button + RELEASE)]);
    let press = (anywhere(), key()).prop_map(|(at, button)| vec![input(at, button)]);
    let path = (
        point(),
        prop::collection::vec(prop_oneof![point(), anywhere()], 0..4),
        mouse(),
        any::<bool>(),
    )
        .prop_map(move |(from, path, button, is_released)| {
            let mut steps = vec![input(from, button)];
            steps.extend(path.iter().map(|&at| input(at, button + DRAG)));
            if is_released {
                let at = path.last().copied().unwrap_or(from);
                steps.push(input(at, button + RELEASE));
            }
            steps
        });
    let part = (any::<prop::sample::Index>(), 1..12_usize).prop_map(move |(first, count)| {
        if blocks.is_empty() {
            return Vec::new();
        }
        let first = first.index(blocks.len());
        let some = &blocks[first..blocks.len().min(first + count)];
        (some.iter())
            .flat_map(|&(x, y, w, h)| {
                let to = (2 * (x + w), 2 * (y + h));
                drag(pixel(ts, (2 * x, 2 * y)), pixel(ts, to), LEFT)
            })
            .collect()
    });
    let one = |text: String| vec![Step::Execute(text)];
    let raw = (
        prop::sample::select(vec!['R', 'R', 'E']),
        (-1..=w, -1..=h),
        (-1..=w + 1, -1..=h + 1),
    )
        .prop_map(move |(kind, (x, y), (w, h))| one(format!("{kind}{x},{y},{w},{h}")));
    let raw_edge = (prop::sample::select(vec!['H', 'V']), -1..=w, -1..=h)
        .prop_map(move |(kind, x, y)| one(format!("{kind}{x},{y}")));
    let raw_solution = "S[01]{0,30}[x1]{0,3}".prop_map(one);
    let odd = prop::sample::select(vec![
        "",
        "S",
        "R",
        "R0,0,1",
        "R0,0,1,1;",
        "R 0, 0, 1, 1",
        "R0 ,0,1,1",
        "R+0,0,1,1junk",
        "R4294967296,0,1,1",
        "R0,0,0,0",
        "E0,0,0,1",
        "H1",
        "H0,1x",
        "V1,0,0",
        "V-1,0",
        "r0,0,1,1",
        "X0,0",
    ])
    .prop_map(move |text| one(text.to_owned()));
    let step = prop_oneof![
        12 => click,
        16 => press,
        16 => path,
        1 => Just(vec![Step::Solve]),
        6 => part,
        4 => raw,
        3 => raw_edge,
        1 => raw_solution,
        2 => odd,
    ];
    prop::collection::vec(step, 0..40)
}

/// Whether C aborts on a button: one is let go while a rectangle is being drawn
/// with the keyboard.
fn aborts_c(pair: &Pair<Rectangles>, raw: i32) -> bool {
    let button = Button::from_raw(raw).expect("a button");
    // The label is only there during such a drag, or without any.
    let label = Rectangles::current_key_label(
        &pair.rust.ui,
        &pair.rust.cur,
        Button::from_raw(0x20d).expect("Enter"),
    );
    button.is_mouse_release() && matches!(label, Some("Done" | "Cancel"))
}

/// Runs a script without the steps on which C aborts. Letting go of a button then
/// does nothing here.
fn play(mut pair: Pair<Rectangles>, steps: &[Step]) -> Result<(), TestCaseError> {
    let can_solve = c_can_solve(&pair.rust.orig);
    for step in steps {
        if matches!(step, Step::Solve) && !can_solve {
            continue;
        }
        if let &Step::Input { x, y, button } = step
            && aborts_c(&pair, button)
        {
            let before = pair.rust.ui.clone();
            let session = &mut pair.rust;
            let button = Button::from_raw(button).expect("a button");
            let result = Rectangles::interpret_move(
                &session.cur,
                &mut session.ui,
                &session.ds,
                x,
                y,
                button,
            );
            prop_assert_eq!(result, MoveResult::Unused);
            prop_assert_eq!(&session.ui, &before);
            continue;
        }
        pair.run(std::slice::from_ref(step))?;
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (
            prop_oneof![1 => any_params(3), 3 => any_params(8)],
            prop_oneof![2 => 1..=48_i32, 1 => 49..=200_i32, 1 => Just(24)],
        )
            .prop_flat_map(|(p, ts)| (Just(p), any_desc(p), Just(ts)))
            .prop_flat_map(|(p, desc, ts)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), steps)
            }),
    ) {
        play(pair(p, &desc, tilesize)?, &steps.concat())?;
    }
}

/// Drags, and keys from the top left corner: both end with C's flash.
#[test]
fn winning_matches_c() {
    let ts = 24;
    for (_, &p) in Rectangles::presets().presets() {
        for seed in 0..2 {
            let (desc, _) = rust_desc(p, format!("win {seed}").as_bytes());
            let blocks = solution(p, &desc);
            let mut dragged = pair(p, &desc, ts).expect("same start");
            let mut typed = pair(p, &desc, ts).expect("same start");
            typed
                .run(&[input((0, 0), 0x20d)])
                .expect("shows the cursor");
            let mut cursor = (0, 0);
            for &(x, y, w, h) in &blocks {
                let (from, to) = ((2 * x, 2 * y), (2 * (x + w), 2 * (y + h)));
                dragged
                    .run(&drag(pixel(ts, from), pixel(ts, to), LEFT))
                    .expect("same play");
                let mut keys = Vec::new();
                for to in [(x, y), (x + w - 1, y + h - 1)] {
                    for (from, to, back, forth) in [
                        (cursor.0, to.0, 0x20b, 0x20c),
                        (cursor.1, to.1, 0x209, 0x20a),
                    ] {
                        let key = if to < from { back } else { forth };
                        keys.extend(vec![input((0, 0), key); from.abs_diff(to) as usize]);
                    }
                    keys.push(input((0, 0), 0x20d));
                    cursor = to;
                }
                typed.run(&keys).expect("same keys");
            }
            for mut pair in [dragged, typed] {
                assert_eq!(Rectangles::status(&pair.rust.cur), GameStatus::Won, "{p:?}");
                // It stays won.
                let (x, y, ..) = *blocks.last().expect("rectangles");
                let edge = if x > 0 {
                    (2 * x, 2 * y + 1)
                } else {
                    (1, 2 * y)
                };
                let at = pixel(ts, edge);
                pair.run(&[input(at, LEFT), input(at, LEFT + RELEASE)])
                    .expect("same play");
                assert_eq!(Rectangles::status(&pair.rust.cur), GameStatus::Won, "{p:?}");
            }
        }
    }
}

/// Solve doesn't win, but the next move does if it keeps the solution.
#[test]
fn a_move_after_solve_wins() {
    let p = Rectangles::default_params();
    let (desc, _) = rust_desc(p, b"solve");
    let (x, y, w, h) = *(solution(p, &desc).iter())
        .find(|&&(_, _, w, h)| w * h > 2)
        .expect("a large rectangle");
    let mut pair = pair(p, &desc, 24).expect("same start");
    pair.run(&[Step::Solve]).expect("same solution");
    assert_eq!(Rectangles::status(&pair.rust.cur), GameStatus::Ongoing);
    pair.run(&[Step::Execute(format!("R{x},{y},{w},{h}"))])
        .expect("same move");
    assert_eq!(Rectangles::status(&pair.rust.cur), GameStatus::Won);
}

/// Every pixel in and around the grid, as the start and the end of a drag, at
/// any tile size.
#[test]
fn pixels_match_c() {
    let p = Params {
        w: 3,
        h: 2,
        ..Rectangles::default_params()
    };
    let (desc, _) = rust_desc(p, b"pixels");
    let state = start(p, &desc);
    for ts in [1, 2, 3, 7, 10, 23, 24, 25, 32, 48, 49, 64, 97, 200, 333] {
        let mut c = CSession::new(CGame::rect(), &encode(p), &desc, ts);
        let mut ui = Rectangles::new_ui(None);
        assert_eq!(Rectangles::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Rectangles::new_drawstate(&state);
        Rectangles::set_size(&mut ds, &p, ts);
        let step = (ts as usize / 24).max(1);
        for y in (-ts..ts * (p.h + 2)).step_by(step) {
            for x in (-ts..ts * (p.w + 2)).step_by(step) {
                // A click here, then drags to and from a corner of the grid.
                let corner = (ts * 3 / 4, ts * 3 / 4);
                for ((x, y), raw) in [
                    ((x, y), LEFT),
                    ((x, y), LEFT + RELEASE),
                    (corner, LEFT),
                    ((x, y), LEFT + RELEASE),
                    ((x, y), RIGHT),
                    (corner, RIGHT + RELEASE),
                    ((0, 0), 0x209 + (x + y).rem_euclid(4)),
                ] {
                    let button = Button::from_raw(raw).expect("a button");
                    let rust = match Rectangles::interpret_move(&state, &mut ui, &ds, x, y, button)
                    {
                        MoveResult::Unused => CMoveResult::Unused,
                        MoveResult::NoEffect => CMoveResult::NoEffect,
                        MoveResult::UiUpdate => CMoveResult::UiUpdate,
                        MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Rectangles>(&mv)),
                    };
                    assert_eq!(rust, c.interpret(x, y, raw), "({x}, {y}) at {ts}");
                    let cursor = Rectangles::cursor_location(&ui, &ds, &state, &p);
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

    // Without a button that is pressed outside the grid, after which C can
    // abort, and without modifiers on mouse buttons: front ends send none, and
    // the mid-end takes such a press for a key, so its release comes unpaired.
    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        steps in prop::collection::vec(
            prop_oneof![
                ((0..=14_i32, 0..=14_i32), mouse()),
                (
                    (-2..16_i32, -2..16_i32),
                    prop_oneof![
                        key().prop_filter("a press", |raw| !matches!(raw & 0xfff, 0x200..=0x202)),
                        mouse().prop_map(|raw| raw + DRAG),
                    ],
                ),
            ],
            0..60,
        ),
    ) {
        let mut c = CMidend::new(CGame::rect(), &seed, true);
        let mut r = Midend::<Rectangles>::new(&seed, true, MidendOptions::default());
        c.new_game();
        r.new_game();
        let ts = 24;
        let size = 7 * ts + 2 * (ts * 3 / 4) + 1;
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
            c_draws(ts, &mut frame.calls);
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
        ["7", "7", "0", "1"],
        ["10", "6", "0.5", "1"],
        ["6", "10", "1.25", "0"],
        ["1", "2", "0", "1"],
        ["1", "1", "0", "1"],
        ["0", "8", "0", "0"],
        ["8", "8", "-0.5", "0"],
        ["99999", "99999", "0", "1"],
        [" 5x", "7", " .5x", "1"],
        ["", "-1", "", "0"],
        ["5", "5", "1e1", "0"],
    ] {
        let mut c = CMidend::new(CGame::rect(), b"dialog", true);
        let mut r = Midend::<Rectangles>::new(b"dialog", true, MidendOptions::default());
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
