//! Differential tests: the Rust `slant` module against C's `slant.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of
//!   arbitrary strings.
//! * Generation: every preset over several seeds, and random sizes in both
//!   difficulties, give C's description and solution; mutated descriptions
//!   validate alike.
//! * The solver, on puzzles with some clues changed or taken away and on
//!   arbitrary clues: the same move or message.
//! * Play: random scripts of clicks, arrow and select keys with modifiers,
//!   the `\`, `/` and backspace keys, solutions, raw moves and junk, on
//!   generated and on arbitrary clues, compared step by step by the shared
//!   driver (`common/mod.rs`). Tiles are at most 48 pixels: above that the
//!   port's lines are wider than C's.
//! * The picture's size and what clicks do, at larger tile sizes.
//! * Winning by clicks, with the completion flash.
//! * The preferences file (what it saves, and its effect on clicks and
//!   frames, but for the ends of faded lines, which C doesn't fade) and the Custom dialog through both mid-ends.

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
use puzzles_games::slant::{Difficulty, Params, Slant};

fn encode(p: &Params) -> String {
    Slant::encode_params(p, true)
}

/// The description and the solution.
fn rust_desc(p: &Params, seed: &[u8]) -> (String, Option<String>) {
    let new = Slant::new_desc(p, &mut RandomState::new(seed), true);
    (new.desc, new.aux)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Slant::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(p)))
        .collect();
    assert_eq!(rust, CGame::slant().presets());
    assert_eq!(rust.len(), 6);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs), so what follows
    /// the last one doesn't start with a digit.
    #[test]
    fn params_decode_encode_validate_match(
        s in "([0-9]{0,9}[xdeh +-]){0,4}[0-9]{0,9}(d[ -~]?)?([a-z,:#][a-z0-9,:#]?)?",
        full: bool,
    ) {
        let c = CGame::slant();
        let mut p = Slant::default_params();
        Slant::decode_params(&mut p, &s);
        prop_assert_eq!(Slant::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Slant::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }
}

fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (
        2..=max,
        2..=max,
        prop::sample::select(vec![Difficulty::Easy, Difficulty::Hard]),
    )
        .prop_map(|(w, h, difficulty)| Params { w, h, difficulty })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, p) in Slant::presets().presets() {
        for seed in 0..15 {
            let seed = format!("{seed}");
            assert_eq!(
                rust_desc(p, seed.as_bytes()),
                CGame::slant().new_desc(&encode(p), seed.as_bytes(), true),
                "{} seed {seed}",
                encode(p)
            );
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(10), seed in seed()) {
        let c = CGame::slant().new_desc(&encode(&p), &seed, true);
        prop_assert_eq!(rust_desc(&p, &seed), c);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in any_params(8),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec!['a', 'y', 'z', 'A', '`', '{', '0', '4', '5', ' ', ',']),
    ) {
        let mut desc = rust_desc(&p, &seed).0;
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Slant::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, CGame::slant().validate_desc(&encode(&p), &desc), "{}", desc);
    }
}

/// A description with arbitrary clues, or a generated one with some clues
/// changed or taken away.
fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let points = ((p.w + 1) * (p.h + 1)) as usize;
    let clue = || prop::sample::select(b"01234aaaa".to_vec());
    let arbitrary = prop::collection::vec(prop::sample::select(b"01122233aaaaaa".to_vec()), points)
        .prop_map(|clues| String::from_utf8(clues).unwrap());
    let changes = prop::collection::vec((0..points, clue()), 0..4);
    let changed = (seed(), changes).prop_map(move |(seed, changes)| {
        let mut clues = Vec::new();
        for c in rust_desc(&p, &seed).0.bytes() {
            match c {
                b'a'..=b'z' => clues.extend((b'a'..=c).map(|_| b'a')),
                _ => clues.push(c),
            }
        }
        for (point, clue) in changes {
            clues[point] = clue;
        }
        String::from_utf8(clues).unwrap()
    });
    prop_oneof![1 => arbitrary, 3 => changed]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(7).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = Slant::new_game(&mut GameCtx::default(), &p, &desc);
        let rust = Slant::solve(&state, &state, None)
            .map(|mv| encode_move::<Slant>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::slant(), &encode(&p), &desc, 32).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(&p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// Button codes as the mid-end passes them on. Those with modifiers do
/// nothing in Slant, but for arrow keys.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let base = prop_oneof![
        4 => prop::sample::select(vec![0x200, 0x202]),
        1 => 0x200..=0x208,
        3 => 0x209..=0x20c,
        3 => prop::sample::select(vec![0x20d, 0x20e]),
        2 => prop::sample::select(b"\\/\x08a".map(i32::from).to_vec()),
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

/// A script for a grid of `w` × `h` squares at `tilesize`.
fn steps(w: i32, h: i32, tilesize: i32) -> impl Strategy<Value = Vec<Step>> {
    let input = (
        0..tilesize * (w + 2) + 2,
        0..tilesize * (h + 2) + 2,
        button(),
    )
        .prop_map(|(x, y, button)| Step::Input { x, y, button });
    let op = || {
        (prop::sample::select(vec!['\\', '/', 'C']), 0..w, 0..h)
            .prop_map(|(c, x, y)| format!("{c}{x},{y}"))
    };
    // Many squares at once, for loops and wrong clues.
    let moves = prop::collection::vec(op(), 0..12).prop_map(|ops| Step::Execute(ops.join(";")));
    let odd = (
        prop::sample::select(vec!["", "S", "S;", "S;S;", ";"]),
        op(),
        prop::sample::select(vec![
            "", ";", ";S", "S", ";;", ";C-1,0", ";/0,99", ";\\ 1, 0",
        ]),
    )
        .prop_map(|(a, b, c)| Step::Execute(format!("{a}{b}{c}")));
    let junk = "[SC/\\\\;0-3, -]{0,8}".prop_map(Step::Execute);
    let step = prop_oneof![
        14 => input,
        1 => Just(Step::Solve),
        6 => moves,
        2 => odd,
        1 => junk,
    ];
    prop::collection::vec(step, 0..50)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(400))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, steps) in (any_params(7), 1..=48_i32).prop_flat_map(|(p, ts)| {
            (Just(p), any_desc(p), Just(ts), steps(p.w, p.h, ts))
        }),
    ) {
        let mut pair = Pair::<Slant>::new(CGame::slant(), &p, &desc, tilesize)?;
        pair.run(&steps)?;
    }
}

/// Above 48 pixels a tile the lines are wider than C's, but the size of the
/// picture and what clicks do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params {
        w: 5,
        h: 4,
        difficulty: Difficulty::Easy,
    };
    let desc = rust_desc(&p, b"large").0;
    let state = Slant::new_game(&mut GameCtx::new(), &p, &desc);
    let mut ui = Slant::new_ui(None);
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::slant(), &encode(&p), &desc, ts);
        assert_eq!(Slant::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Slant::new_drawstate(&state);
        Slant::set_size(&mut ds, &p, ts);
        for y in (0..ts * 6).step_by(7) {
            for x in (0..ts * 7).step_by(7) {
                let button = Button::from_raw(0x200).unwrap();
                let rust = match Slant::interpret_move(&state, &mut ui, &ds, x, y, button) {
                    MoveResult::Unused => CMoveResult::Unused,
                    MoveResult::NoEffect => CMoveResult::NoEffect,
                    MoveResult::UiUpdate => CMoveResult::UiUpdate,
                    MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Slant>(&mv)),
                };
                assert_eq!(rust, c.interpret(x, y, 0x200), "({x}, {y}) at {ts}");
            }
        }
    }
}

/// Wrong lines everywhere, then the solution by clicks: the flash is C's.
#[test]
fn winning_by_clicks_matches_c() {
    let ts = 32;
    for (_, p) in Slant::presets().presets() {
        for seed in 0..3 {
            let (desc, aux) = rust_desc(p, format!("win {seed}").as_bytes());
            let mut pair = Pair::<Slant>::new(CGame::slant(), p, &desc, ts).expect("same start");
            // One click draws the wrong line, and a second one the right one.
            let once = aux.as_deref().unwrap().bytes().enumerate();
            let clicks: Vec<_> = once
                .clone()
                .chain(once)
                .map(|(i, slash)| Step::Input {
                    x: ts + ts * (i as i32 % p.w) + 5,
                    y: ts + ts * (i as i32 / p.w) + 5,
                    button: if slash == b'\\' { 0x202 } else { 0x200 },
                })
                .collect();
            pair.run(&clicks).expect("same play");
            assert_eq!(Slant::status(&pair.rust.cur), GameStatus::Won, "{p:?}");
        }
    }
}

// ---------------------------------------------------------------------
// The mid-end

/// Both mid-ends with a preferences file: what they save, what clicks do and
/// how lines connected to the border look.
#[test]
fn preferences_match_c() {
    for prefs in [
        "",
        "left-button=/\n",
        "left-button=\\\nfade-grounded=true\n",
        "fade-grounded=true\nleft-button=/\n",
        "left-button=x\nfade-grounded=maybe\n",
    ] {
        let mut c = CMidend::new(CGame::slant(), b"prefs", true);
        let mut r = Midend::<Slant>::new(b"prefs", true, MidendOptions::default());
        let c_load = c.load_prefs(prefs.as_bytes());
        let r_load = r
            .load_prefs(&mut prefs.as_bytes())
            .map_err(|e| e.to_string());
        assert_eq!(r_load, c_load, "{prefs}");
        c.new_game();
        c.size(321, 321, false, 1.0);
        r.new_game();
        r.size(321, 321, false, 1.0);
        let mut saved = Vec::new();
        r.save_prefs(&mut saved).unwrap();
        assert_eq!(saved, c.save_prefs(), "{prefs}");
        let mut faded_dots = 0;
        // The left button down a diagonal, then the right one elsewhere.
        let clicks = (0..8).map(|i| (i, i, 0x200)).chain([
            (3, 4, 0x202),
            (0, 7, 0x202),
            (0, 7, 0x202),
            (6, 1, 0x200),
        ]);
        for (x, y, button) in clicks {
            let (x, y) = (32 * x + 40, 32 * y + 40);
            r.process_key(x, y, Button::from_raw(button).unwrap());
            c.process_key(x, y, button);
            let mut save = Vec::new();
            r.serialise(&mut save).unwrap();
            assert_eq!(
                String::from_utf8_lossy(&save),
                String::from_utf8_lossy(&c.serialise()),
                "{prefs}"
            );
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut frame);
            let (frame, c_frame) = (frame.to_string(), c.force_redraw());
            assert_eq!(frame.lines().count(), c_frame.lines().count(), "{prefs}");
            for (line, c_line) in frame.lines().zip(c_frame.lines()) {
                // C leaves the single pixels at the ends of faded lines dark.
                let is_faded_dot = line.ends_with(" 1 1 8")
                    && [" 1 1 3", " 1 1 4"].contains(&&c_line[c_line.len() - 6..])
                    && line[..line.len() - 1] == c_line[..c_line.len() - 1];
                assert!(
                    line == c_line || is_faded_dot,
                    "{prefs}: {line}, C {c_line}"
                );
                faded_dots += usize::from(is_faded_dot);
            }
        }
        assert_eq!(faded_dots > 0, prefs.contains("grounded=true"), "{prefs}");
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["8", "10", "0"],
        ["6", "4", "1"],
        ["1", "8", "0"],
        ["7", "0", "1"],
        ["99999", "99999", "0"],
        [" 5x", "+6", "1"],
    ] {
        let mut c = CMidend::new(CGame::slant(), b"dialog", true);
        let mut r = Midend::<Slant>::new(b"dialog", true, MidendOptions::default());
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
