//! Differential tests: the Rust `net` module against C's `net.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random sizes, with and
//!   without wrapping, barriers and a unique solution, give C's
//!   description and solution.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * The solver, on generated and on arbitrary grids: the same move or
//!   message.
//! * Play: random scripts of clicks, arrow and select keys with modifiers,
//!   letter keys (jumbling too), solutions, raw moves and junk, on generated
//!   and on arbitrary descriptions, compared step by step by the shared
//!   driver (`common/mod.rs`). Tiles are at most 48 pixels: above that the
//!   port's wires are wider than C's.
//! * The picture's size and what clicks do, at larger tile sizes.
//! * Winning by a click, with C's completion flash.
//! * Both mid-ends, stopped in the middle of turns and of undoing and
//!   redoing them, after Solve, and with the preference on and off: the same
//!   frame, status and save file.
//! * Restoring the saved UI from arbitrary text.
//! * The Custom dialog through both mid-ends.
//!
//! C loops forever in `findloop_run` if a tile has the same neighbour twice
//! in a row, which happens in grids two tiles wide or high: while it shuffles
//! any but 2x2, and while it draws those that wrap round. The random tests
//! leave these out ([`c_generates`], [`c_draws`]).

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;
use std::sync::atomic::{AtomicBool, Ordering};

use c_oracle::{CGame, CMidend};
use c_oracle::{CMoveResult, CSession};
use common::{CColours, Pair, RustSession, Step, encode as encode_move};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::net::{Net, Params};

/// C's index for each palette entry: the port gives the outlines, the source
/// and the cursor, which C draws in the wires' and tiles' colours, entries of
/// their own (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 3, 3, 3, 3, 3, 1, 0];

fn decode(s: &str) -> Params {
    let mut p = Net::default_params();
    Net::decode_params(&mut p, s);
    p
}

fn encode(p: &Params) -> String {
    Net::encode_params(p, true)
}

/// The description and the solution.
fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> (String, Option<String>) {
    let new = Net::new_desc(p, &mut RandomState::new(seed), interactive);
    (new.desc, new.aux)
}

fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<Net>, TestCaseError> {
    Pair::with_c_colours(CGame::net(), p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Net::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(p)))
        .collect();
    assert_eq!(rust, CGame::net().presets());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    // No `x` after `b`: C would read a hexadecimal probability there, which
    // `parse::atof` leaves out.
    #[test]
    fn params_decode_encode_validate_match(
        s in "[ +-]?[0-9]{0,9}(x[ +-]?[0-9]{0,9})?([wa:#-]|b[ +-]?[0-9.]{0,8}(e-?[0-9])?){0,4}",
        full: bool,
    ) {
        let c = CGame::net();
        let p = decode(&s);
        prop_assert_eq!(Net::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Net::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Valid sizes up to `max`, as C reads them back from their encoding (`%g`
/// rounds the probability).
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    let probability = prop_oneof![Just(0.0), Just(1.0), 0.0..=1.0_f32];
    (1..=max, 1..=max, any::<bool>(), any::<bool>(), probability)
        .prop_map(|(w, h, wrapping, unique, barrier_probability)| {
            let p = Params {
                w,
                h,
                wrapping,
                unique,
                barrier_probability,
            };
            decode(&encode(&p))
        })
        .prop_filter("valid", |p| Net::validate_params(p, true).is_ok())
}

/// Whether C always finishes generating a puzzle of this size.
fn c_generates(p: &Params) -> bool {
    (p.w != 2 && p.h != 2) || (p.w, p.h) == (2, 2)
}

/// Whether C can draw every position of this size.
fn c_draws(p: &Params) -> bool {
    !p.wrapping || (p.w != 2 && p.h != 2)
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    let c = CGame::net();
    for (_, p) in Net::presets().presets() {
        for seed in 0..200 {
            let seed = format!("{seed}");
            assert_eq!(
                rust_desc(p, seed.as_bytes(), true),
                c.new_desc(&encode(p), seed.as_bytes(), true),
                "{}#{seed}",
                encode(p)
            );
        }
    }
}

/// The grids of C's comments on the solver, long thin ones, and narrow ones
/// with seeds that C finishes.
#[test]
fn special_grids_generate_c_descriptions() {
    let c = CGame::net();
    for (id, seeds) in [
        ("13x11w", 12300..12310),
        ("48x25w", 820_543..820_545),
        ("30x30", 0..2),
        ("3x20w", 0..20),
        ("1x12w", 0..40),
        ("12x1w", 0..40),
        ("1x2wa", 0..40),
        ("2x1", 0..40),
        ("2x2", 0..40),
        ("2x2wa", 0..40),
        ("2x3", 0..22),
        ("3x2", 0..15),
        ("2x5", 3..6),
        ("5x2", 0..4),
    ] {
        for seed in seeds {
            let seed = format!("{seed}");
            assert_eq!(
                rust_desc(&decode(id), seed.as_bytes(), true),
                c.new_desc(id, seed.as_bytes(), true),
                "{id}#{seed}"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(12).prop_filter("C hangs", c_generates),
        seed in seed(),
        interactive: bool,
    ) {
        prop_assert_eq!(
            rust_desc(&p, &seed, interactive),
            CGame::net().new_desc(&encode(&p), &seed, interactive)
        );
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(4),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec!['0', 'f', 'A', 'g', 'v', 'h', ' ', 'V']),
    ) {
        let (mut desc, _) = rust_desc(&p, &seed, false);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Net::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::net().validate_desc(&encode(&p), &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0x1000, 0x2000, 0x3000]);
    let arrows = (0x209..=0x20c, mods).prop_map(|(b, m)| b | m);
    let keys = prop::sample::select(b"aAsSdDfFjJx4".to_vec()).prop_map(i32::from);
    prop_oneof![
        6 => arrows,
        4 => prop::sample::select(vec![0x20d, 0x20e, 0x120d, 0x220e]),
        10 => 0x200..=0x202,
        1 => 0x200..=0x208,
        1 => prop::sample::select(vec![0xa00, 0xa01, 0xa02, 0x1200, 0x2202]),
        6 => keys,
        1 => prop::sample::select(vec![0x1061, 0x4000 | i32::from(b'4')]),
    ]
}

/// The pixels across a grid, its border and a little more.
fn point(w: i32, h: i32, ts: i32) -> impl Strategy<Value = (i32, i32)> {
    (-ts..ts * (w + 1) + 40, -ts..ts * (h + 1) + 40)
}

fn steps(w: i32, h: i32, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let input =
        (point(w, h, tilesize), button()).prop_map(|((x, y), button)| Step::Input { x, y, button });
    let op =
        ("[ACFL]", 0..w, "[ +]?", 0..h).prop_map(|(op, x, sign, y)| format!("{op}{x},{sign}{y}"));
    let ops = prop::collection::vec(op, 0..5);
    let several = ("[JS]?;?", ops, ";?", ";?")
        .prop_map(|(kind, ops, sep, end)| Step::Execute(format!("{kind}{}{end}", ops.join(&sep))));
    let outside =
        ("[ACFL]", -1..=w, -1..=h).prop_map(|(op, x, y)| Step::Execute(format!("{op}{x},{y}")));
    let junk = "[ACFLJS0-9;, +-]{0,8}".prop_map(Step::Execute);
    let step = prop_oneof![
        20 => input,
        1 => Just(Step::Solve),
        4 => several,
        1 => outside,
        1 => junk,
    ];
    prop::collection::vec(step, 0..40)
}

/// A generated description, or one with any tiles and barriers.
fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let area = p.w as usize * p.h as usize;
    let tile = "[0-9a-fA-F]([vh]{1,3})?";
    prop_oneof![
        2 => seed().prop_map(move |seed| rust_desc(&p, &seed, true).0),
        1 => prop::collection::vec(tile, area).prop_map(|tiles| tiles.concat()),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (any_params(6).prop_filter("C hangs", c_draws), 1..=48_i32)
            .prop_flat_map(|(p, ts)| (Just(p), any_desc(p), Just(ts), steps(p.w, p.h, ts))),
    ) {
        pair(&p, &desc, tilesize)?.run(&steps)?;
    }

    /// Where the port draws wider wires than C, the picture is still as
    /// large and every click still does the same.
    #[test]
    fn large_tiles_only_change_the_drawing(
        (p, seed, tilesize, clicks) in (
            any_params(6).prop_filter("C hangs", c_draws),
            seed(),
            49..=400_i32,
        )
            .prop_flat_map(|(p, seed, ts)| {
                let clicks = prop::collection::vec((point(p.w, p.h, ts), button()), 1..20);
                (Just(p), Just(seed), Just(ts), clicks)
            }),
    ) {
        let desc = rust_desc(&p, &seed, true).0;
        let mut rust = RustSession::<Net>::new(&p, &desc, tilesize);
        let mut c = CSession::new(CGame::net(), &encode(&p), &desc, tilesize);
        prop_assert_eq!(Net::compute_size(&p, tilesize, &rust.ui), c.size(tilesize));
        for ((x, y), raw) in clicks {
            let button = Button::from_raw(raw).expect("a valid button");
            let result = Net::interpret_move(&rust.cur, &mut rust.ui, &rust.ds, x, y, button);
            let result = match result {
                MoveResult::Unused => CMoveResult::Unused,
                MoveResult::NoEffect => CMoveResult::NoEffect,
                MoveResult::UiUpdate => CMoveResult::UiUpdate,
                MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Net>(&mv)),
            };
            prop_assert_eq!(result, c.interpret(x, y, raw), "{:?} at ({}, {})", button, x, y);
        }
    }

    /// The solver without the generator's solution, also where there is none
    /// or more than one.
    #[test]
    fn solving_matches(
        (p, desc) in any_params(9).prop_filter("C hangs", c_draws).prop_flat_map(|p| (Just(p), any_desc(p))),
        moves in prop::collection::vec((0..9_i32, 0..9_i32, "[ACFL]"), 0..12),
    ) {
        let mut pair = pair(&p, &desc, 32)?;
        let moves: Vec<_> = moves
            .into_iter()
            .map(|(x, y, op)| Step::Execute(format!("{op}{x},{y}")))
            .chain([Step::Solve])
            .collect();
        pair.run(&moves)?;
    }
}

/// A puzzle one turn from its solution is won by the click that turns the
/// tile back, with the flash.
#[test]
fn winning_by_a_click_matches_c() {
    let ts = 32;
    for id in ["2x2", "3x3b1", "5x4w", "4x7wb0.5a", "1x5"] {
        let p = decode(id);
        let (_, aux) = rust_desc(&p, b"win", true);
        let desc = aux.expect("a solution");
        for (w, h) in [(0, 0), (p.w - 1, p.h - 1)] {
            let click = |button| Step::Input {
                x: 16 + ts * w + ts / 2,
                y: 16 + ts * h + ts / 2,
                button,
            };
            let mut pair = pair(&p, &desc, ts).expect("same start");
            pair.run(&[click(0x200)]).expect("same play");
            // A solved description isn't complete until the first move.
            let lost = Net::status(&pair.rust.cur) == GameStatus::Ongoing;
            pair.run(&[click(0x202)]).expect("same play");
            assert_eq!(Net::status(&pair.rust.cur), GameStatus::Won, "{id}");
            assert!(lost, "{id}");
            // Lost again, but still completed.
            pair.run(&[click(0x200), click(0x201), click(0x200), Step::Solve])
                .expect("same play");
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end: undo and redo animate too, and Solve knows the solution

/// One step for both mid-ends.
#[derive(Clone, Copy, Debug)]
enum Act {
    Key(i32),
    Solve,
    ToggleLoops,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec![
            "2x2#a", "3x4wab1#b", "4x3b1#c", "4x4b0.5#d", "5x3w#e", "1x3#f", "3x3:abcdef012",
            "3x3w:3v6h9cc5369", "2x2:36c9",
        ]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    8 => (0x209..=0x20c, prop::sample::select(vec![0, 0, 0x1000, 0x2000]))
                        .prop_map(|(b, m)| Act::Key(b | m)),
                    6 => prop::sample::select(vec![0x20d, 0x20e]).prop_map(Act::Key),
                    6 => prop::sample::select(b"asdfj".to_vec())
                        .prop_map(|b| Act::Key(i32::from(b))),
                    8 => prop::sample::select(b"ur".to_vec())
                        .prop_map(|b| Act::Key(i32::from(b))),
                    1 => Just(Act::Solve),
                    1 => Just(Act::ToggleLoops),
                ],
                prop::sample::select(vec![0.0_f32, 0.01, 0.05, 0.1, 0.2, 0.5]),
            ),
            0..40,
        ),
    ) {
        // C's harness only has a seed while it makes a mid-end, so C's UI
        // always jumbles from an empty one.
        let mut c = CMidend::new(CGame::net(), b"", true);
        let mut r = Midend::<Net>::new(b"", true, MidendOptions::default());
        prop_assert_eq!(c.game_id(id), Ok(()));
        prop_assert!(r.game_id(id).is_ok());
        c.new_game();
        r.new_game();
        prop_assert_eq!(r.size(120, 120, false, 1.0), c.size(120, 120, false, 1.0));
        let mut loops = true;
        for (act, dt) in script {
            match act {
                Act::Key(button) => {
                    let b = Button::from_raw(button).expect("scripts use valid codes");
                    r.process_key(0, 0, b);
                    c.process_key(0, 0, button);
                }
                Act::Solve => {
                    let solved = r.solve().map_err(|e| e.message().to_owned());
                    prop_assert_eq!(solved, c.solve());
                }
                Act::ToggleLoops => {
                    loops = !loops;
                    let text = format!("unlocked-loops={loops}\n");
                    prop_assert!(r.load_prefs(&mut text.as_bytes()).is_ok());
                    prop_assert_eq!(c.load_prefs(text.as_bytes()), Ok(()));
                }
            }
            r.timer(dt);
            c.timer(dt);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            prop_assert_eq!(frame.to_string(), c.force_redraw(), "after {:?} + {}", act, dt);
            prop_assert_eq!(Some(r.status_text()), c.status_text());
            let mut saved = Vec::new();
            r.serialise(&mut saved).expect("in memory");
            let c_saved = c.serialise();
            prop_assert_eq!(String::from_utf8_lossy(&saved), String::from_utf8_lossy(&c_saved));
        }
    }
}

/// C's Net asks for a random seed whenever a game starts. The harness must not
/// give it that of a mid-end another test is making at the same time.
#[test]
fn seeds_of_other_threads_dont_reach_c() {
    let jumbled = || {
        let mut c = CMidend::new(CGame::net(), b"", true);
        c.game_id("4x3b1#c").expect("a valid ID");
        c.new_game();
        c.process_key(0, 0, i32::from(b'j'));
        c.serialise()
    };
    let expected = jumbled();
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        scope.spawn(|| {
            while !done.load(Ordering::Relaxed) {
                drop(CMidend::new(CGame::net(), b"other", true));
            }
        });
        let same = (0..2000).all(|_| jumbled() == expected);
        done.store(true, Ordering::Relaxed);
        assert!(same, "a jumble took another mid-end's seed");
    });
}

/// The scroll position and the source come back from a save file, unless
/// they aren't on the grid.
#[test]
fn damaged_ui_loads_alike() {
    let mut r = Midend::<Net>::new(b"", true, MidendOptions::default());
    assert!(r.game_id("4x3w#ui").is_ok());
    r.new_game();
    let mut saved = Vec::new();
    r.serialise(&mut saved).expect("in memory");
    let saved = String::from_utf8(saved).expect("text");
    let line = "UI      :9:O0,0;C2,1";
    assert!(saved.contains(line), "{saved}");
    for ui in [
        "O3,2;C0,0",
        "O1,1",
        "O1,1;C4,0",
        "O-1,0;C1,1",
        "O 1,+2;C3, 2 and more",
        "O1,1; C2,2",
        "o1,1;C2,2",
        "",
    ] {
        let damaged = saved.replace(line, &format!("UI      :{}:{ui}", ui.len()));
        let mut r = Midend::<Net>::new(b"", true, MidendOptions::default());
        let mut c = CMidend::new(CGame::net(), b"", true);
        let r_loaded = r
            .deserialise(&mut damaged.as_bytes())
            .map_err(|e| e.to_string());
        assert_eq!(r_loaded, c.deserialise(damaged.as_bytes()), "{ui:?}");
        let mut out = Vec::new();
        r.serialise(&mut out).expect("in memory");
        assert_eq!(out, c.serialise(), "{ui:?}");
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["5", "3", "0", "0.25", "1"],
        ["3", "6", "1", "1", "0"],
        ["1", "1", "0", "0", "1"],
        ["0", "4", "0", "0", "1"],
        ["2", "4", "1", "0", "1"],
        ["2", "2", "1", "0", "0"],
        ["4", "4", "0", "-0.5", "1"],
        ["4", "4", "0", "1.5", "1"],
        ["99999", "99999", "0", "0", "1"],
        [" 4x", "+3", "1", ".5e0 or so", "1"],
    ] {
        let mut c = CMidend::new(CGame::net(), b"dialog", true);
        let mut r = Midend::<Net>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let _ = match &item.value {
                ConfigValue::String(value) => writeln!(text, "{}|-|string|{value}", item.name),
                ConfigValue::Bool(value) => {
                    writeln!(text, "{}|-|bool|{}", item.name, u8::from(*value))
                }
                ConfigValue::Choices { .. } => unreachable!("Net has no choices"),
            };
        }
        assert_eq!(Some(text), c.get_config(0));

        let mut items = config.items;
        for (item, v) in items.iter_mut().zip(values) {
            item.value = match item.value {
                ConfigValue::Bool(_) => ConfigValue::Bool(v == "1"),
                _ => ConfigValue::String(v.to_owned()),
            };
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
