//! Differential tests: the Rust `inertia` module against C's `inertia.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random sizes, give C's
//!   description.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * The solver's route, move for move, on generated and arbitrary grids.
//! * Play: random scripts of cursor keys, keypad digits, clicks, solutions
//!   and raw moves, on generated and on arbitrary descriptions, compared
//!   step by step by the shared driver (`common/mod.rs`). Squares are at
//!   most 48 pixels: above that the port draws wider lines than C. The
//!   picture's size and what clicks do are compared at larger sizes too.
//! * Following a route to the end, and leaving it on the way.
//! * Both mid-ends, stopped in the middle of moves, deaths and wins, and of
//!   undoing and redoing them: the same frame, status and save file.
//! * The Custom dialog through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{CColours, Pair, RustSession, Step};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameCtx, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::inertia::{Inertia, Params};

/// C's index for each palette entry: the port splits C's outline, highlight,
/// lowlight and dead player's colours by use (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 3, 1, 2, 2, 5];

/// C's `CURSOR_SELECT`.
const SELECT: i32 = 0x20d;

fn decode(s: &str) -> Params {
    let mut p = Inertia::default_params();
    Inertia::decode_params(&mut p, s);
    p
}

fn encode(p: Params) -> String {
    Inertia::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8], interactive: bool) -> (String, Option<String>) {
    let new = Inertia::new_desc(&p, &mut RandomState::new(seed), interactive);
    (new.desc, new.aux)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Inertia>, TestCaseError> {
    Pair::with_c_colours(CGame::inertia(), &p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Inertia::presets()
        .presets()
        .map(|(name, &p)| (name.to_owned(), encode(p)))
        .collect();
    assert_eq!(rust, CGame::inertia().presets());
}

fn check_params(s: &str, full: bool) {
    let c = CGame::inertia();
    let p = decode(s);
    assert_eq!(Inertia::encode_params(&p, full), c.encode_params(s, full));
    let rust = Inertia::validate_params(&p, full).map_err(|e| e.message().to_owned());
    assert_eq!(rust, c.validate_params(s, full), "{s}");
}

/// Every number fits in an `int`: what C's `atoi` makes of larger ones
/// differs between systems.
#[test]
fn size_limits_match() {
    for s in [
        "46340x46341",
        "46341x46341",
        "2x1073741823",
        "2x1073741824",
        "1073741824x2",
        "2147483647",
        "-2x-3",
        "2x2",
        "2x3",
        "5x1",
        "",
    ] {
        check_params(s, true);
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn params_decode_encode_validate_match(
        s in "[ +-]?[0-9]{0,2}(x[ +-]?[0-9]{0,2})?[a-z,:#]{0,2}",
        full: bool,
    ) {
        check_params(&s, full);
    }
}

/// Valid parameters with sides up to `max`.
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (2..=max, 2..=max)
        .prop_map(|(w, h)| Params { w, h })
        .prop_filter("too small", |p| Inertia::validate_params(p, true).is_ok())
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    let c = CGame::inertia();
    for (_, &p) in Inertia::presets().presets() {
        for seed in 0..200 {
            let seed = format!("{seed}");
            assert_eq!(
                rust_desc(p, seed.as_bytes(), true),
                c.new_desc(&encode(p), seed.as_bytes(), true),
                "{p:?}#{seed}"
            );
        }
    }
}

/// For these the generator gives up on 50 grids in a row, and then accepts
/// gems that are further apart.
#[test]
fn hard_grids_generate_c_descriptions() {
    for (id, seed) in [
        ("2x25", "21"),
        ("2x30", "4"),
        ("3x40", "14"),
        ("30x30", "0"),
    ] {
        assert_eq!(
            rust_desc(decode(id), seed.as_bytes(), true),
            CGame::inertia().new_desc(id, seed.as_bytes(), true),
            "{id}#{seed}"
        );
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(500))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(16),
        seed in seed(),
        interactive: bool,
    ) {
        prop_assert_eq!(
            rust_desc(p, &seed, interactive),
            CGame::inertia().new_desc(&encode(p), &seed, interactive)
        );
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(5),
        seed in seed(),
        edits in prop::collection::vec(
            (
                0..4_u8,
                any::<prop::sample::Index>(),
                prop::sample::select(vec!['b', 'g', 'm', 's', 'w', 'S', 'G', '?', ' ', 'é']),
            ),
            0..4,
        ),
    ) {
        let (desc, _) = rust_desc(p, &seed, false);
        let mut letters: Vec<char> = desc.chars().collect();
        for (edit, at, ch) in edits {
            let at = at.index(letters.len() + 1);
            match edit {
                0 => letters.truncate(at),
                1 => letters.insert(at, ch),
                _ if at < letters.len() => letters[at] = ch,
                _ => {}
            }
        }
        let desc: String = letters.into_iter().collect();
        let rust = Inertia::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::inertia().validate_desc(&encode(p), &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Solving and play

/// A generated description, or any mix of squares with one start and at
/// least one gem, which often can't be solved.
fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let area = (p.w * p.h) as usize;
    let squares = prop::sample::select(vec!['b', 'b', 'b', 'g', 'm', 's', 'w']);
    prop_oneof![
        1 => seed().prop_map(move |seed| rust_desc(p, &seed, true).0),
        1 => (prop::collection::vec(squares, area), 0..area, 1..area).prop_map(
            move |(mut squares, start, gem)| {
                squares[start] = 'S';
                squares[(start + gem) % area] = 'g';
                squares.into_iter().collect()
            },
        ),
    ]
}

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    prop_oneof![
        8 => 0x209..=0x20c,
        10 => 0x4030..=0x4039,
        10 => Just(SELECT),
        8 => Just(0x200),
        1 => 0x200..=0x20e,
        1 => prop::sample::select(vec![
            0x1200, 0x4200, 0x4209, 0x1209, 0x2209, 0x120d, 0x5038, i32::from(b'8'), i32::from(b'a'),
        ]),
    ]
}

fn steps(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let (w, h) = ((p.w + 2) * tilesize, (p.h + 2) * tilesize);
    let input = (-tilesize..w + tilesize, -tilesize..h + tilesize, button())
        .prop_map(|(x, y, button)| Step::Input { x, y, button });
    let raw = "[0-7]x?".prop_map(Step::Execute);
    let route = "S[0-7]{1,6}".prop_map(Step::Execute);
    let junk = prop::sample::select(vec!["", "S", "8", "-1", " 3", "+2", "x", "17", "s1"])
        .prop_map(|text| Step::Execute(text.to_owned()));
    let step = prop_oneof![
        16 => input,
        5 => raw,
        1 => route,
        1 => junk,
        2 => Just(Step::Solve),
    ];
    prop::collection::vec(step, 0..40)
}

fn game() -> impl Strategy<Value = (Params, String, i32, Vec<Step>)> {
    (any_params(9), 1..=48_i32)
        .prop_flat_map(|(p, tilesize)| (Just(p), any_desc(p), Just(tilesize), steps(p, tilesize)))
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn play_matches((p, desc, tilesize, steps) in game()) {
        pair(p, &desc, tilesize)?.run(&steps)?;
    }

    /// Where the port draws wider lines than C, the picture is still as
    /// large and every click still does the same.
    #[test]
    fn large_squares_only_change_the_drawing(
        (p, desc, tilesize, clicks) in (any_params(9), 49..=400_i32).prop_flat_map(|(p, ts)| {
            let click = (-ts..(p.w + 3) * ts, -ts..(p.h + 3) * ts);
            (Just(p), any_desc(p), Just(ts), prop::collection::vec(click, 1..20))
        }),
    ) {
        let mut rust = RustSession::<Inertia>::new(&p, &desc, tilesize);
        let mut c = CSession::new(CGame::inertia(), &encode(p), &desc, tilesize);
        prop_assert_eq!(Inertia::compute_size(&p, tilesize, &rust.ui), c.size(tilesize));
        let left = Button::from_raw(0x200).expect("the left button");
        for (x, y) in clicks {
            let result = match Inertia::interpret_move(&rust.cur, &mut rust.ui, &rust.ds, x, y, left) {
                MoveResult::Unused => CMoveResult::Unused,
                MoveResult::NoEffect => CMoveResult::NoEffect,
                MoveResult::UiUpdate => CMoveResult::UiUpdate,
                MoveResult::Move(mv) => CMoveResult::Move(common::encode::<Inertia>(&mv)),
            };
            prop_assert_eq!(result, c.interpret(x, y, 0x200), "at ({}, {})", x, y);
        }
    }

    #[test]
    fn routes_match((p, desc) in any_params(20).prop_flat_map(|p| (Just(p), any_desc(p)))) {
        let state = Inertia::new_game(&mut GameCtx::new(), &p, &desc);
        let rust = Inertia::solve(&state, &state, None)
            .map(|mv| common::encode::<Inertia>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::inertia(), &encode(p), &desc, 32).solve(None);
        prop_assert_eq!(rust, c);
    }

    /// Following the arrow wins, also after leaving the route on the way.
    #[test]
    fn following_the_route_wins(
        p in any_params(8),
        seed in seed(),
        detours in prop::collection::vec((0..12_usize, 0x209..=0x20c_i32), 0..3),
    ) {
        let (desc, _) = rust_desc(p, &seed, true);
        let mut pair = pair(p, &desc, 32)?;
        pair.run(&[Step::Solve])?;
        let key = |button| Step::Input { x: 0, y: 0, button };
        for (moves, detour) in detours {
            pair.run(&vec![key(SELECT); moves])?;
            pair.run(&[key(detour)])?;
        }
        for _ in 0..2000 {
            if Inertia::status(&pair.rust.cur) == GameStatus::Won {
                break;
            }
            let before = Inertia::text_format(&pair.rust.cur);
            pair.run(&[key(SELECT)])?;
            if Inertia::text_format(&pair.rust.cur) == before {
                // A detour onto a mine, or to where no route goes back from.
                return Ok(());
            }
        }
        prop_assert_eq!(Inertia::status(&pair.rust.cur), GameStatus::Won);
        // The ball can play on.
        pair.run(&[key(0x209), key(0x20a), key(0x20b), key(0x20c), key(SELECT), Step::Solve])?;
    }
}

// ---------------------------------------------------------------------
// The mid-end: undo and redo animate too

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec![
            "10x8#a", "6x5#b", "3x2#c", "2x3#d", "3x3:Sgbbmbwbg", "4x2:Sgbmbbgw", "5x2:gSgbmbbbbb",
        ]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    10 => 0x209..=0x20c,
                    8 => 0x4031..=0x4039,
                    8 => Just(SELECT),
                    8 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')]),
                    2 => Just(0),
                ],
                prop::sample::select(vec![0.0_f32, 0.01, 0.05, 0.1, 0.2, 0.5]),
            ),
            0..40,
        ),
    ) {
        let mut c = CMidend::new(CGame::inertia(), b"frames", true);
        let mut r = Midend::<Inertia>::new(b"frames", true, MidendOptions::default());
        prop_assert_eq!(c.game_id(id), Ok(()));
        prop_assert!(r.game_id(id).is_ok());
        c.new_game();
        r.new_game();
        prop_assert_eq!(r.size(400, 400, false, 1.0), c.size(400, 400, false, 1.0));
        for (button, dt) in script {
            if button == 0 {
                let solved = r.solve().map_err(|e| e.message().to_owned());
                prop_assert_eq!(solved, c.solve());
            } else {
                r.process_key(0, 0, Button::from_raw(button).expect("a valid code"));
                c.process_key(0, 0, button);
            }
            r.timer(dt);
            c.timer(dt);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            prop_assert_eq!(frame.to_string(), c.force_redraw(), "after {:#x} + {}", button, dt);
            prop_assert_eq!(Some(r.status_text()), c.status_text());
            let mut saved = Vec::new();
            r.serialise(&mut saved).expect("in memory");
            let c_saved = c.serialise();
            prop_assert_eq!(String::from_utf8_lossy(&saved), String::from_utf8_lossy(&c_saved));
        }
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["4", "4"],
        ["1", "9"],
        ["2", "2"],
        ["-3", "9"],
        [" 6x", "+4 or so"],
        ["", "5"],
    ] {
        let mut c = CMidend::new(CGame::inertia(), b"dialog", true);
        let mut r = Midend::<Inertia>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let value = item.as_str().expect("two numbers");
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
