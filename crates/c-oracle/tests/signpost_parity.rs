//! Differential tests: the Rust `signpost` module against C's `signpost.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary
//!   strings.
//! * Generation: every preset over many seeds, and random sizes, give C's
//!   description; mutated descriptions validate alike.
//! * The solver, on arbitrary numbers and arrows, which may contradict each
//!   other: the same move or the same error.
//! * Play: random scripts of drags along the arrows and elsewhere, with every
//!   mouse button and with the keyboard, unlinking, hints, solutions, raw
//!   moves and junk, on generated and on arbitrary puzzles, compared step by
//!   step by the shared driver (`common/mod.rs`). Tiles are at most 48 pixels:
//!   above that the lines are wider than C's, and only the size of the picture
//!   and what clicks and drags do are compared.
//! * Winning by dragging forwards, backwards and with the keyboard, with both
//!   kinds of completion flash.
//! * The Custom dialog and the preference through both mid-ends.
//!
//! Left out: the text format of grids that aren't square, which C writes
//! wrong or outside its buffer, and pressing a mouse button during a drag, on
//! which an assertion in C fails.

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
use puzzles_games::signpost::{Move, Params, Signpost, State};

/// Column and row steps of the arrows `a` to `h`.
const STEPS: [(i32, i32); 8] = [
    (0, -1),
    (1, -1),
    (1, 0),
    (1, 1),
    (0, 1),
    (-1, 1),
    (-1, 0),
    (-1, -1),
];

fn encode(p: Params) -> String {
    Signpost::encode_params(&p, true)
}

fn rust_desc(p: Params, seed: &[u8]) -> String {
    let new = Signpost::new_desc(&p, &mut RandomState::new(seed), true);
    assert_eq!(new.aux, None);
    new.desc
}

fn start(p: Params, desc: &str) -> State {
    Signpost::new_game(&mut GameCtx::new(), &p, desc)
}

fn pair(p: Params, desc: &str, tilesize: i32) -> Result<Pair<Signpost>, TestCaseError> {
    let game = CGame::signpost();
    if p.w == p.h {
        Pair::new(game, &p, desc, tilesize)
    } else {
        Pair::without_text(game, &p, desc, tilesize)
    }
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    let rust: Vec<_> = Signpost::presets()
        .presets()
        .map(|(name, p)| (name.to_owned(), encode(*p)))
        .collect();
    assert_eq!(rust, CGame::signpost().presets());
    assert_eq!(rust.len(), 6);
}

proptest! {
    /// Digit runs of at most 9 digits (see flip_parity.rs), so what follows
    /// the last one doesn't start with a digit.
    #[test]
    fn params_decode_encode_validate_match(
        s in "([0-9]{0,9}[xc +-]){0,3}[0-9]{0,9}([a-z,:#][a-z0-9,:#]?)?",
        full: bool,
    ) {
        let c = CGame::signpost();
        let mut p = Signpost::default_params();
        Signpost::decode_params(&mut p, &s);
        prop_assert_eq!(Signpost::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Signpost::validate_params(&p, full).map_err(|e| e.message().to_owned());
        prop_assert_eq!(rust, c.validate_params(&s, full));
    }

    #[test]
    fn small_and_large_params_validate_alike(
        w in -2..=3_i32,
        h in prop_oneof![-2..=3_i32, 715_827_880..=715_827_885, Just(i32::MAX)],
        full: bool,
    ) {
        for (w, h) in [(w, h), (h, w)] {
            let s = format!("{w}x{h}");
            let mut p = Signpost::default_params();
            Signpost::decode_params(&mut p, &s);
            let rust = Signpost::validate_params(&p, full).map_err(|e| e.message().to_owned());
            prop_assert_eq!(rust, CGame::signpost().validate_params(&s, full), "{}", s);
        }
    }
}

fn any_params(max: i32) -> impl Strategy<Value = Params> {
    (1..=max, 1..=max, any::<bool>()).prop_map(|(w, h, corners)| Params { w, h, corners })
}

/// As [`any_params`], but without a grid of one square, which isn't generated.
fn generated_params(max: i32) -> impl Strategy<Value = Params> {
    any_params(max).prop_filter("one square", |p| p.w * p.h > 1)
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Signpost::presets().presets() {
        for seed in 0..60 {
            let seed = format!("{seed}");
            let c = CGame::signpost().new_desc(&encode(p), seed.as_bytes(), true);
            let rust = (rust_desc(p, seed.as_bytes()), None);
            assert_eq!(rust, c, "{} seed {seed}", encode(p));
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(600))]

    #[test]
    fn random_params_generate_c_descriptions(p in generated_params(9), seed in seed()) {
        let c = CGame::signpost().new_desc(&encode(p), &seed, true);
        prop_assert_eq!((rust_desc(p, &seed), None), c);
    }

    #[test]
    fn mutated_descriptions_validate_alike(
        p in generated_params(6),
        seed in seed(),
        cut in any::<prop::sample::Index>(),
        edit in 0..4_u8,
        ch in prop::sample::select(vec![
            'a', 'h', 'i', 'z', 'A', '`', '0', '1', '4', '9', '/', ':', 'I', ' ', '-',
        ]),
    ) {
        let mut desc = rust_desc(p, &seed);
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert(at, ch),
            2 if at < desc.len() => desc.replace_range(at..=at, ch.encode_utf8(&mut [0; 4])),
            _ => {}
        }
        let rust = Signpost::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::signpost().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 48)?;
        }
    }
}

/// A square that shows no number has none at all more often than not.
fn encode_squares(squares: &[(usize, u8)]) -> String {
    let mut desc = String::new();
    for &(number, arrow) in squares {
        if number != 0 {
            let _ = write!(desc, "{number}");
        }
        desc.push(char::from(b'a' + arrow));
    }
    desc
}

/// The number and arrow of each square of a description.
fn decode_squares(desc: &str) -> Vec<(usize, u8)> {
    let mut number = 0;
    let mut squares = Vec::new();
    for c in desc.bytes() {
        if c.is_ascii_digit() {
            number = number * 10 + usize::from(c - b'0');
        } else {
            squares.push((std::mem::take(&mut number), c - b'a'));
        }
    }
    squares
}

/// A description with arbitrary arrows and numbers, which can be there twice
/// or make the puzzle impossible, or a generated one with some squares
/// changed.
fn any_desc(p: Params) -> impl Strategy<Value = String> {
    let n = (p.w * p.h) as usize;
    let square = move || (prop_oneof![3 => Just(0), 1 => 1..=n], 0..8_u8);
    let arbitrary = prop::collection::vec(square(), n).prop_map(|squares| encode_squares(&squares));
    let changes = prop_oneof![
        2 => Just(Vec::new()),
        1 => prop::collection::vec((0..n, square()), 1..4),
    ];
    let changed = (seed(), changes).prop_map(move |(seed, changes)| {
        let mut squares = decode_squares(&rust_desc(p, &seed));
        for (at, square) in changes {
            squares[at] = square;
        }
        encode_squares(&squares)
    });
    prop_oneof![1 => arbitrary, 3 => changed]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn solver_matches(
        (p, desc) in any_params(8).prop_flat_map(|p| (Just(p), any_desc(p))),
    ) {
        let state = start(p, &desc);
        let rust = Signpost::solve(&state, &state, None)
            .map(|mv| encode_move::<Signpost>(&mv))
            .map_err(|e| e.message().to_owned());
        let c = CSession::new(CGame::signpost(), &encode(p), &desc, 48).solve(None);
        prop_assert_eq!(rust, c, "{}:{}", encode(p), desc);
    }
}

// ---------------------------------------------------------------------
// Play

/// What a script does, before it is known where the arrows point.
#[derive(Clone, Debug)]
enum Action {
    /// A link along the arrow of a square, so many squares away, made as a
    /// move or by dragging.
    Link {
        from: prop::sample::Index,
        distance: usize,
        how: How,
    },
    Step(Step),
}

#[derive(Clone, Copy, Debug)]
enum How {
    Forwards,
    Backwards,
    Move,
}

/// Button codes as the mid-end passes them on.
fn button() -> impl Strategy<Value = i32> {
    let mods = prop::sample::select(vec![0, 0, 0, 0, 0, 0, 0x1000, 0x2000, 0x4000, 0x0800]);
    let base = prop_oneof![
        6 => 0x200..=0x208,
        8 => 0x209..=0x20c,
        6 => prop::sample::select(vec![0x20d, 0x20e]),
        3 => prop::sample::select(vec![0x78, 0x58]),
        1 => prop::sample::select(vec![0x08, 0x1b, 0x48, 0x68, 0x31]),
    ];
    (base, mods).prop_map(|(b, m)| b | m)
}

fn actions(p: Params, tilesize: i32) -> impl Strategy<Value = Vec<Action>> {
    let Params { w, h, .. } = p;
    let n = (w * h) as usize;
    let link = (
        any::<prop::sample::Index>(),
        1..=4_usize,
        prop::sample::select(vec![How::Forwards, How::Backwards, How::Move]),
    )
        .prop_map(|(from, distance, how)| Action::Link {
            from,
            distance,
            how,
        });
    let input = (
        -2..tilesize * (w + 1) + 2,
        -2..tilesize * (h + 1) + 2,
        button(),
    )
        .prop_map(|(x, y, button)| Step::Input { x, y, button });
    let unlink = (
        prop::sample::select(vec!['C', 'X', 'c', 'S']),
        -1..=w,
        -1..=h,
    )
        .prop_map(|(c, x, y)| Step::Execute(format!("{c}{x},{y}")));
    let any_link = (-1..=w, -1..=h, -1..=w, -1..=h)
        .prop_map(|(x, y, x2, y2)| Step::Execute(format!("L{x},{y}-{x2},{y2}")));
    // "Solutions" with any numbers and arrows.
    let filled = prop::collection::vec((0..=n, 0..8_u8), n)
        .prop_map(|squares| Step::Execute(format!("S{}", encode_squares(&squares))));
    let odd = prop::sample::select(vec![
        "",
        "S",
        "L",
        "C",
        "H ",
        "h",
        "L0,0",
        "L0,0-",
        "L0,0-1",
        "L0,0 -0,1",
        "L0,0-0, 1",
        "L 0,0-0,1x",
        "C0",
        "C0,0x",
        "C 0,+0",
        "X0 ,0",
        "C0,0,0",
        "LC0,0",
        "X4294967296,0",
    ])
    .prop_map(|text| Step::Execute(text.to_owned()));
    let step = prop_oneof![
        40 => input,
        8 => unlink,
        3 => any_link,
        1 => filled,
        2 => odd,
        2 => Just(Step::Execute("H".to_owned())),
        1 => Just(Step::Solve),
    ]
    .prop_map(Action::Step);
    prop::collection::vec(prop_oneof![1 => link, 1 => step], 0..60)
}

/// The steps for an action.
fn steps(p: Params, arrows: &[(usize, u8)], tilesize: i32, action: &Action) -> Vec<Step> {
    let &Action::Link {
        from,
        distance,
        how,
    } = action
    else {
        let Action::Step(step) = action else {
            unreachable!("the other kind of action");
        };
        return vec![step.clone()];
    };
    let from = from.index(arrows.len()) as i32;
    let (dx, dy) = STEPS[usize::from(arrows[from as usize].1)];
    let from = (from % p.w, from / p.w);
    let to = (from.0 + dx * distance as i32, from.1 + dy * distance as i32);
    let pixel = |x: i32| x * tilesize + tilesize;
    let drag = |from: (i32, i32), to: (i32, i32), press: i32| {
        [(from, press), (to, press + 3), (to, press + 6)]
            .map(|((x, y), button)| Step::Input {
                x: pixel(x),
                y: pixel(y),
                button,
            })
            .to_vec()
    };
    match how {
        How::Forwards => drag(from, to, 0x200),
        How::Backwards => drag(to, from, 0x202),
        How::Move => vec![Step::Execute(format!(
            "L{},{}-{},{}",
            from.0, from.1, to.0, to.1
        ))],
    }
}

/// Runs the steps, but for mouse buttons pressed during a drag with the mouse.
fn run(pair: &mut Pair<Signpost>, steps: &[Step]) -> Result<(), TestCaseError> {
    for step in steps {
        let is_press = matches!(step, &Step::Input { button, .. }
            if Button::from_raw(button).is_some_and(|b| b.mods.is_empty() && b.is_mouse_down()));
        let ui = &pair.rust.ui;
        if !(is_press && ui.is_dragging() && !ui.is_cursor_visible()) {
            pair.run(std::slice::from_ref(step))?;
        }
    }
    Ok(())
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, actions) in (
            prop_oneof![1 => any_params(3), 4 => any_params(7)],
            prop_oneof![1 => 1..=48_i32, 1 => Just(48)],
        ).prop_flat_map(|(p, ts)| {
            (Just(p), any_desc(p), Just(ts), actions(p, ts))
        }),
    ) {
        let mut pair = pair(p, &desc, tilesize)?;
        let arrows = decode_squares(&desc);
        for action in &actions {
            run(&mut pair, &steps(p, &arrows, tilesize, action))?;
        }
    }
}

/// Above 48 pixels a tile the lines are wider than C's, but the size of the
/// picture and what clicks and drags do are the same.
#[test]
fn large_tiles_match_c() {
    let p = Params {
        w: 4,
        h: 4,
        corners: true,
    };
    let desc = rust_desc(p, b"large");
    let state = start(p, &desc);
    for ts in [49, 64, 97, 200] {
        let mut c = CSession::new(CGame::signpost(), &encode(p), &desc, ts);
        let mut ui = Signpost::new_ui(None);
        assert_eq!(Signpost::compute_size(&p, ts, &ui), c.size(ts));
        let mut ds = Signpost::new_drawstate(&state);
        Signpost::set_size(&mut ds, &p, ts);
        let mut both = |x: i32, y: i32, raw: i32| {
            let button = Button::from_raw(raw).unwrap();
            let rust = match Signpost::interpret_move(&state, &mut ui, &ds, x, y, button) {
                MoveResult::Unused => CMoveResult::Unused,
                MoveResult::NoEffect => CMoveResult::NoEffect,
                MoveResult::UiUpdate => CMoveResult::UiUpdate,
                MoveResult::Move(mv) => CMoveResult::Move(encode_move::<Signpost>(&mv)),
            };
            assert_eq!(rust, c.interpret(x, y, raw), "{raw:#x} at ({x}, {y}), {ts}");
        };
        // From every square, and to pixels all over the picture.
        let end = ts * 5;
        for (i, (y, x)) in (0..end)
            .step_by(11)
            .flat_map(|y| (0..end).step_by(11).map(move |x| (y, x)))
            .enumerate()
        {
            let i = i as i32;
            both(ts * (i % 4) + ts, ts * (i / 4 % 4) + ts, 0x200);
            both(x, y, 0x203);
            both(x, y, 0x206);
            both(x, y, 0x200);
            both(ts * (i % 4) + ts, ts * (i / 4 % 4) + ts, 0x206);
        }
    }
}

/// The squares in the order of the path, from the solver's move.
fn path(p: Params, desc: &str) -> Vec<(i32, i32)> {
    let state = start(p, desc);
    let Ok(Move::Solve(squares)) = Signpost::solve(&state, &state, None) else {
        panic!("{p:?}: no solution");
    };
    let mut path = vec![(0, 0); squares.len()];
    for (i, (number, _)) in squares.into_iter().enumerate() {
        path[number as usize - 1] = (i as i32 % p.w, i as i32 / p.w);
    }
    path
}

fn input(x: i32, y: i32, button: i32) -> Step {
    Step::Input { x, y, button }
}

/// The arrow keys from one square to another.
fn keys(from: (i32, i32), to: (i32, i32)) -> impl Iterator<Item = Step> {
    let across = if to.0 < from.0 { 0x20b } else { 0x20c };
    let down = if to.1 < from.1 { 0x209 } else { 0x20a };
    std::iter::repeat_n(across, from.0.abs_diff(to.0) as usize)
        .chain(std::iter::repeat_n(down, from.1.abs_diff(to.1) as usize))
        .map(|key| input(0, 0, key))
}

/// Links made with the left button from the start, with the right one from
/// the end, and with the keyboard from the middle: each ends with C's flash.
#[test]
fn winning_matches_c() {
    for (_, &p) in Signpost::presets().presets() {
        for seed in 0..3 {
            let desc = rust_desc(p, format!("win {seed}").as_bytes());
            let path = path(p, &desc);
            let pixel = |(x, y): (i32, i32)| (x * 48 + 48, y * 48 + 48);
            let drag = |from, to, press| {
                let ((x, y), (x2, y2)) = (pixel(from), pixel(to));
                [
                    input(x, y, press),
                    input(x2, y2, press + 3),
                    input(x2, y2, press + 6),
                ]
            };
            let links: Vec<_> = path.windows(2).map(|pair| (pair[0], pair[1])).collect();
            let half = links.len() / 2;

            let mut forwards = pair(p, &desc, 48).expect("same start");
            let mut backwards = pair(p, &desc, 48).expect("same start");
            let mut typed = pair(p, &desc, 48).expect("same start");
            for &(from, to) in &links {
                run(&mut forwards, &drag(from, to, 0x200)).expect("same play");
            }
            for &(from, to) in links.iter().rev() {
                run(&mut backwards, &drag(to, from, 0x202)).expect("same play");
            }
            let mut at = (0, 0);
            run(&mut typed, &[input(0, 0, 0x20d)]).expect("shows the cursor");
            for &(from, to) in links[half..].iter().chain(&links[..half]) {
                let steps: Vec<_> = keys(at, from)
                    .chain([input(0, 0, 0x20d)])
                    .chain(keys(from, to))
                    .chain([input(0, 0, 0x20d)])
                    .collect();
                run(&mut typed, &steps).expect("same keys");
                at = to;
            }
            for pair in [forwards, backwards, typed] {
                assert_eq!(Signpost::status(&pair.rust.cur), GameStatus::Won, "{p:?}");
            }
        }
    }
}

/// The last number of a typed-in puzzle needn't be given. C then links its
/// square again after its link is removed.
#[test]
fn the_last_number_keeps_its_square_as_in_c() {
    let p = Params {
        w: 3,
        h: 1,
        corners: false,
    };
    let mut pair = pair(p, "1cca", 48).expect("same start");
    for mv in [
        "L0,0-1,0", "L1,0-2,0", "C2,0", "C1,0", "L1,0-2,0", "X0,0", "H",
    ] {
        pair.run(&[Step::Execute(mv.to_owned())]).expect(mv);
    }
}

// ---------------------------------------------------------------------
// The mid-end

/// Both mid-ends with a preferences file: what they save, and the frames of
/// the completion flash.
#[test]
fn preferences_match_c() {
    for prefs in [
        "",
        "flash-type=gears\n",
        "flash-type=unidirectional\n",
        "flash-type=x\n",
    ] {
        let mut c = CMidend::new(CGame::signpost(), b"prefs", true);
        let mut r = Midend::<Signpost>::new(b"prefs", true, MidendOptions::default());
        let c_load = c.load_prefs(prefs.as_bytes());
        let r_load = r
            .load_prefs(&mut prefs.as_bytes())
            .map_err(|e| e.to_string());
        assert_eq!(r_load, c_load, "{prefs}");
        c.new_game();
        c.size(240, 240, false, 1.0);
        r.new_game();
        r.size(240, 240, false, 1.0);
        let mut saved = Vec::new();
        r.save_prefs(&mut saved).unwrap();
        assert_eq!(saved, c.save_prefs(), "{prefs}");

        let id = r.get_game_id().expect("a game");
        assert_eq!(Some(&id), c.get_game_id().as_ref());
        let (_, desc) = id.split_once(':').expect("a descriptive ID");
        for pair in path(Signpost::default_params(), desc).windows(2) {
            for ((x, y), button) in [(pair[0], 0x200), (pair[1], 0x206)] {
                let (x, y) = (x * 48 + 48, y * 48 + 48);
                r.process_key(x, y, Button::from_raw(button).unwrap());
                c.process_key(x, y, button);
            }
        }
        for _ in 0..9 {
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut frame);
            assert_eq!(frame.to_string(), c.force_redraw(), "{prefs}");
            r.timer(0.09);
            c.timer(0.09);
        }
        let mut save = Vec::new();
        r.serialise(&mut save).unwrap();
        assert_eq!(
            String::from_utf8_lossy(&save),
            String::from_utf8_lossy(&c.serialise()),
            "{prefs}"
        );
    }
}

#[test]
fn custom_dialog_matches_c() {
    for (size, corners) in [
        (["5", "4"], true),
        (["4", "6"], false),
        (["1", "5"], false),
        (["2", "1"], true),
        (["1", "1"], true),
        (["0", "8"], true),
        (["7", "-1"], false),
        (["65536", "65536"], false),
        ([" 5x", "+6"], true),
    ] {
        let mut c = CMidend::new(CGame::signpost(), b"dialog", true);
        let mut r = Midend::<Signpost>::new(b"dialog", true, MidendOptions::default());
        let config = r.get_config(ConfigKind::Settings).expect("a Custom dialog");
        let mut text = format!("{}\n", config.title);
        for item in &config.items {
            let (kind, value) = match &item.value {
                ConfigValue::String(value) => ("string", value.clone()),
                ConfigValue::Bool(value) => ("bool", i32::from(*value).to_string()),
                ConfigValue::Choices { .. } => panic!("{item:?}"),
            };
            let _ = writeln!(text, "{}|-|{kind}|{value}", item.name);
        }
        assert_eq!(Some(text), c.get_config(0));

        let mut items = config.items;
        items[0].value = ConfigValue::String(size[0].to_owned());
        items[1].value = ConfigValue::String(size[1].to_owned());
        items[2].value = ConfigValue::Bool(corners);
        let r_ok = r
            .set_config(ConfigKind::Settings, &items)
            .map_err(|e| e.message().to_owned());
        let c_corners = if corners { "1" } else { "0" };
        let c_ok = c.set_config(0, &[size[0], size[1], c_corners]);
        assert_eq!(r_ok, c_ok, "{size:?}");
        if r_ok.is_ok() {
            r.new_game();
            c.new_game();
            assert_eq!(r.get_game_id(), c.get_game_id(), "{size:?}");
        }
    }
}
