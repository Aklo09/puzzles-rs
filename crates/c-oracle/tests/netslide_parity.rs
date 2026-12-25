//! Differential tests: the Rust `netslide` module against C's
//! `netslide.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: the presets over many seeds, and random sizes, with and
//!   without wrapping, barriers and a number of shuffling moves, give C's
//!   description and solution.
//! * Description validation of mutated descriptions: same verdict and
//!   message.
//! * Play: random scripts of clicks on and around the arrows, arrow and
//!   select keys, raw slides by any distance, solutions and junk, on
//!   generated and on arbitrary descriptions, compared step by step by the
//!   shared driver (`common/mod.rs`). Tiles are at most 48 pixels: above
//!   that the port draws wider lines than C. The picture's size and what
//!   clicks do are compared at larger sizes too.
//! * Winning by a click, with C's completion flash.
//! * Both mid-ends, stopped in the middle of slides and of undoing and
//!   redoing them, and after Solve: the same frame, status and save file.
//! * The Custom dialog through both mid-ends.

#![cfg(feature = "oracle")]

mod common;

use std::fmt::Write as _;

use c_oracle::{CGame, CMidend, CMoveResult, CSession};
use common::{CColours, Pair, RustSession, Step, encode};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::ConfigValue;
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameStatus, MoveResult};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::random::RandomState;
use puzzles_games::netslide::{Netslide, Params};

/// C's index for each palette entry: the port gives the cursor, the
/// outlines and the centre, which C draws in the wires' colours, entries of
/// their own (also in `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 7, 8, 5, 3, 3, 3, 3];

fn decode(s: &str) -> Params {
    let mut p = Netslide::default_params();
    Netslide::decode_params(&mut p, s);
    p
}

/// The description and the solution.
fn rust_desc(p: &Params, seed: &[u8], interactive: bool) -> (String, Option<String>) {
    let new = Netslide::new_desc(p, &mut RandomState::new(seed), interactive);
    (new.desc, new.aux)
}

fn pair(p: &Params, desc: &str, tilesize: i32) -> Result<Pair<Netslide>, TestCaseError> {
    Pair::with_c_colours(CGame::netslide(), p, desc, tilesize, C_COLOURS)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Netslide::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), Netslide::encode_params(p, true)))
        .collect();
    assert_eq!(rust, CGame::netslide().presets());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    // No `x` after `b`: C would read a hexadecimal probability there, which
    // `parse::atof` leaves out.
    #[test]
    fn params_decode_encode_validate_match(
        s in "[0-9]{0,9}(x[0-9]{0,9}w?(b[ +-]?[0-9.]{0,8}(e-?[0-9])?)?(m[ +-]?[0-9]{0,9})?)?[a-w,:#]{0,2}",
        full: bool,
    ) {
        let c = CGame::netslide();
        let p = decode(&s);
        prop_assert_eq!(Netslide::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Netslide::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

/// Sizes up to `max`, as C reads them back from their encoding (`%g`
/// rounds the probability).
fn any_params(max: i32) -> impl Strategy<Value = Params> {
    let probability = prop_oneof![Just(0.0), Just(1.0), 0.0..=1.0_f32];
    let movetarget = prop_oneof![Just(0), 1..=40_i32];
    (2..=max, 2..=max, any::<bool>(), probability, movetarget).prop_map(
        |(w, h, wrapping, barrier_probability, movetarget)| {
            let p = Params {
                w,
                h,
                wrapping,
                barrier_probability,
                movetarget,
            };
            decode(&Netslide::encode_params(&p, true))
        },
    )
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    let c = CGame::netslide();
    for (_, p) in Netslide::presets().presets() {
        let encoded = Netslide::encode_params(p, true);
        for seed in 0..200 {
            let seed = format!("{seed}");
            assert_eq!(
                rust_desc(p, seed.as_bytes(), true),
                c.new_desc(&encoded, seed.as_bytes(), true),
                "{encoded}#{seed}"
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn random_params_generate_c_descriptions(
        p in any_params(12),
        seed in seed(),
        interactive: bool,
    ) {
        let encoded = Netslide::encode_params(&p, true);
        prop_assert_eq!(
            rust_desc(&p, &seed, interactive),
            CGame::netslide().new_desc(&encoded, &seed, interactive)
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
        let rust = Netslide::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let encoded = Netslide::encode_params(&p, true);
        prop_assert_eq!(rust, CGame::netslide().validate_desc(&encoded, &desc), "{}", desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Buttons as the mid-end passes them on, modifiers included.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0x1000, 0x2000, 0x3000]);
    let arrows = (0x209..=0x20c, mods).prop_map(|(b, m)| b | m);
    prop_oneof![
        8 => arrows,
        4 => prop::sample::select(vec![0x20d, 0x20e]),
        5 => prop::sample::select(vec![0x200, 0x202]),
        1 => 0x200..=0x208,
        1 => prop::sample::select(vec![0x1200, 0x120d, 0x220e, i32::from(b'a'), 0x4000 | i32::from(b'4')]),
    ]
}

/// A point, usually on an arrow.
fn point(w: i32, h: i32, ts: i32) -> impl Strategy<Value = (i32, i32)> {
    let anywhere = (-3 * ts..ts * (w + 4), -3 * ts..ts * (h + 4));
    let at_side = (prop::bool::ANY, 0..ts, 0..ts * h)
        .prop_map(move |(right, x, y)| (if right { ts * (w + 1) } else { 0 } + x, ts + y));
    let above_or_below = (prop::bool::ANY, 0..ts * w, 0..ts)
        .prop_map(move |(below, x, y)| (ts + x, if below { ts * (h + 1) } else { 0 } + y));
    prop_oneof![1 => anywhere, 2 => at_side, 2 => above_or_below]
}

fn steps(w: i32, h: i32, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let input =
        (point(w, h, tilesize), button()).prop_map(|((x, y), button)| Step::Input { x, y, button });
    let most = h.max(w) + 1;
    let slide = ("[RC]", -1..=w.max(h), "[ +]?", -most..=most, "[ ,x]?")
        .prop_map(|(line, i, sign, by, junk)| Step::Execute(format!("{line}{i},{sign}{by}{junk}")));
    let area = w as usize * h as usize;
    let solution = prop::collection::vec("[0-9a-fA-F]", area)
        .prop_map(|digits| Step::Execute(format!("S{}", digits.concat())));
    let junk = "[RCSx0-9a-g, +-]{0,6}".prop_map(Step::Execute);
    let step = prop_oneof![
        20 => input,
        1 => Just(Step::Solve),
        4 => slide,
        1 => solution,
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

fn game() -> impl Strategy<Value = (Params, String, i32, Vec<Step>)> {
    (any_params(6), 1..=48_i32).prop_flat_map(|(p, tilesize)| {
        (
            Just(p),
            any_desc(p),
            Just(tilesize),
            steps(p.w, p.h, tilesize),
        )
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn play_matches((p, desc, tilesize, steps) in game()) {
        pair(&p, &desc, tilesize)?.run(&steps)?;
    }

    /// Where the port draws wider lines than C, the picture is still as
    /// large and every click still does the same.
    #[test]
    fn large_tiles_only_change_the_drawing(
        (p, seed, tilesize, clicks) in (any_params(6), seed(), 49..=400_i32)
            .prop_flat_map(|(p, seed, ts)| {
                let clicks = prop::collection::vec((point(p.w, p.h, ts), button()), 1..20);
                (Just(p), Just(seed), Just(ts), clicks)
            }),
    ) {
        let desc = rust_desc(&p, &seed, true).0;
        let mut rust = RustSession::<Netslide>::new(&p, &desc, tilesize);
        let mut c = CSession::new(
            CGame::netslide(),
            &Netslide::encode_params(&p, true),
            &desc,
            tilesize,
        );
        prop_assert_eq!(Netslide::compute_size(&p, tilesize, &rust.ui), c.size(tilesize));
        for ((x, y), raw) in clicks {
            let button = Button::from_raw(raw).expect("a valid button");
            let result =
                Netslide::interpret_move(&rust.cur, &mut rust.ui, &rust.ds, x, y, button);
            let result = match result {
                MoveResult::Unused => CMoveResult::Unused,
                MoveResult::NoEffect => CMoveResult::NoEffect,
                MoveResult::UiUpdate => CMoveResult::UiUpdate,
                MoveResult::Move(mv) => CMoveResult::Move(encode::<Netslide>(&mv)),
            };
            prop_assert_eq!(result, c.interpret(x, y, raw), "{:?} at ({}, {})", button, x, y);
        }
    }
}

/// A puzzle shuffled by one slide is won by the click that slides it back,
/// with the flash.
#[test]
fn winning_by_a_click_matches_c() {
    let ts = 48;
    let mid = ts / 2;
    for id in ["2x2m1", "3x3b1m1", "5x4wm1", "4x7wb0.5m1", "3x3wm1"] {
        let p = decode(id);
        let (desc, aux) = rust_desc(&p, b"win", true);
        let solution = aux.expect("a solution");
        let click = |(x, y): (i32, i32), button: i32| Step::Input {
            x: ts * (x + 1) + mid,
            y: ts * (y + 1) + mid,
            button,
        };
        let arrows = (0..p.w)
            .flat_map(|x| [(x, -1), (x, p.h)])
            .chain((0..p.h).flat_map(|y| [(-1, y), (p.w, y)]));
        let mut wins = 0;
        for arrow in arrows {
            let mut pair = pair(&p, &desc, ts).expect("same start");
            pair.run(&[click(arrow, 0x200)]).expect("same play");
            if Netslide::status(&pair.rust.cur) == GameStatus::Won {
                wins += 1;
                // And on from there: lost again, but still completed.
                pair.run(&[
                    click(arrow, 0x200),
                    click(arrow, 0x202),
                    Step::Execute(solution.clone()),
                    click(arrow, 0x202),
                ])
                .expect("same play");
            }
        }
        assert!(wins > 0, "{id}:{desc}");
    }
}

// ---------------------------------------------------------------------
// The mid-end: undo and redo animate too, and Solve knows the solution

/// One step for both mid-ends.
#[derive(Clone, Copy, Debug)]
enum Act {
    Key(i32),
    Solve,
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(300))]

    #[test]
    fn midend_frames_match(
        id in prop::sample::select(vec![
            "2x2#a", "2x3wb1#b", "3x2b1m5#c", "4x4b0.5#d", "5x3w#e", "3x3m1#f", "3x3:abcdef012",
        ]),
        script in prop::collection::vec(
            (
                prop_oneof![
                    12 => (0x209..=0x20c).prop_map(Act::Key),
                    8 => prop::sample::select(vec![0x20d, 0x20e]).prop_map(Act::Key),
                    8 => prop::sample::select(vec![i32::from(b'u'), i32::from(b'r')])
                        .prop_map(Act::Key),
                    1 => Just(Act::Solve),
                ],
                prop::sample::select(vec![0.0_f32, 0.01, 0.05, 0.1, 0.2, 0.5]),
            ),
            0..40,
        ),
    ) {
        let mut c = CMidend::new(CGame::netslide(), b"frames", true);
        let mut r = Midend::<Netslide>::new(b"frames", true, MidendOptions::default());
        prop_assert_eq!(c.game_id(id), Ok(()));
        prop_assert!(r.game_id(id).is_ok());
        c.new_game();
        r.new_game();
        prop_assert_eq!(r.size(400, 400, false, 1.0), c.size(400, 400, false, 1.0));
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

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["5", "3", "0", "0.25", "0"],
        ["3", "6", "1", "1", "12"],
        ["1", "4", "0", "0", "0"],
        ["4", "4", "0", "-0.5", "0"],
        ["4", "4", "0", "1.5", "0"],
        ["4", "4", "1", "0", "-1"],
        ["99999", "99999", "0", "0", "0"],
        [" 4x", "+3", "1", ".5e0 or so", "7 moves"],
    ] {
        let mut c = CMidend::new(CGame::netslide(), b"dialog", true);
        let mut r = Midend::<Netslide>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let _ = match &item.value {
                ConfigValue::String(value) => writeln!(text, "{}|-|string|{value}", item.name),
                ConfigValue::Bool(value) => {
                    writeln!(text, "{}|-|bool|{}", item.name, u8::from(*value))
                }
                ConfigValue::Choices { .. } => unreachable!("Netslide has no choices"),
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
