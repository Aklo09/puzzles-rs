//! Differential tests: the Rust `loopy` module against C's `loopy.c`.
//!
//! * Presets, and parameter decoding, encoding and validation of arbitrary strings.
//! * Generation: every preset, every kind of grid at every difficulty, and random
//!   parameters give C's description; descriptions with mutated clues validate alike.
//! * The solver, on generated puzzles, some with a clue changed, and on arbitrary clues in
//!   all kinds of grid: the same move from Solve, also for puzzles that it can't finish.
//! * Play: random scripts of clicks with a mouse and a stylus, keys, parts of the solution,
//!   raw moves and junk, with all preferences, compared step by step by the shared driver
//!   (`common/mod.rs`).
//! * Draw traces, at any tile size.
//! * Winning by clicks on every kind of grid.
//! * The Custom dialog, the preferences, and play, through both mid-ends.
//!
//! C aborts on Penrose grids without a tile, and in the solver if two edges would have to be
//! both the same and opposite. The tests leave these out.

use std::fmt::Write as _;

use crate::common::{CColours, Pair, Step};
use c_oracle::{CGame, CMidend};
use proptest::prelude::*;
use puzzles_core::button::Button;
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::RecordingDrawing;
use puzzles_core::game::{Game, GameCtx, GameStatus};
use puzzles_core::grid::{Grid, Tiling};
use puzzles_core::midend::{ConfigKind, Midend, MidendOptions};
use puzzles_core::preset::{PresetEntry, PresetMenu};
use puzzles_core::random::RandomState;
use puzzles_games::loopy::{Difficulty, Loopy, Outcome, Params, State, solve};

/// C's colour for each of the port's: clues and dots have their own (also in
/// `theme_parity.rs`).
const C_COLOURS: &[usize] = &[0, 1, 2, 3, 4, 5, 6, 1, 1];

const DIFFICULTIES: [Difficulty; 4] = [
    Difficulty::Easy,
    Difficulty::Normal,
    Difficulty::Tricky,
    Difficulty::Hard,
];

/// The kinds of grid in Loopy's order, each with a width and height that is small, but
/// large enough for puzzles of every difficulty.
const GRIDS: [(Tiling, i32); 18] = [
    (Tiling::Square, 3),
    (Tiling::Triangular, 3),
    (Tiling::Honeycomb, 3),
    (Tiling::SnubSquare, 3),
    (Tiling::Cairo, 4),
    (Tiling::GreatHexagonal, 3),
    (Tiling::Octagonal, 3),
    (Tiling::Kites, 3),
    (Tiling::Floret, 2),
    (Tiling::Dodecagonal, 2),
    (Tiling::GreatDodecagonal, 2),
    (Tiling::PenroseP2, 6),
    (Tiling::PenroseP3, 6),
    (Tiling::GreatGreatDodecagonal, 2),
    (Tiling::Kagome, 3),
    (Tiling::CompassDodecagonal, 2),
    (Tiling::Hats, 6),
    (Tiling::Spectres, 6),
];

fn encode(p: Params) -> String {
    Loopy::encode_params(&p, true)
}

fn decode(s: &str) -> Params {
    let mut p = Loopy::default_params();
    Loopy::decode_params(&mut p, s);
    p
}

fn rust_desc(p: Params, seed: &[u8]) -> String {
    Loopy::new_desc(&p, &mut RandomState::new(seed), true).desc
}

fn c_desc(params: &str, seed: &[u8]) -> String {
    CGame::loopy().new_desc(params, seed, true).0
}

fn start(p: Params, desc: &str) -> State {
    Loopy::new_game(&mut GameCtx::new(), &p, desc)
}

/// The grid that a description is for, with the clues.
fn grid(p: Params, desc: &str) -> (Grid, String) {
    let (grid_desc, clues) = match desc.split_once('_') {
        Some((grid, clues)) => (Some(grid), clues),
        None => (None, desc),
    };
    let tiling = GRIDS[p.grid_type as usize].0;
    let grid = Grid::new(tiling, p.w, p.h, grid_desc).expect("a valid description");
    (grid, clues.to_owned())
}

/// Whether C can solve it without aborting.
fn is_safe_to_solve(p: Params, desc: &str) -> bool {
    solve(&start(p, desc), Difficulty::Hard).0 != Outcome::Contradiction
}

/// The two preferences: whether edges without a line show, and how clicks follow.
type Prefs = (bool, usize);

fn choose(items: &mut [ConfigItem], (shows, follow): Prefs) {
    items[0].value = ConfigValue::Bool(shows);
    if let ConfigValue::Choices { selected, .. } = &mut items[1].value {
        *selected = follow;
    }
}

fn pair(p: Params, desc: &str, ts: i32, prefs: Prefs) -> Result<Pair<Loopy>, TestCaseError> {
    let mut pair = Pair::with_c_colours(CGame::loopy(), &p, desc, ts, C_COLOURS)?;
    let mut items = Loopy::prefs(&pair.rust.ui);
    choose(&mut items, prefs);
    Loopy::set_prefs(&mut pair.rust.ui, &items);
    pair.rust.ds = Loopy::new_drawstate(&pair.rust.cur);
    Loopy::set_size(&mut pair.rust.ds, &p, ts);
    pair.c.choose(0, i32::from(prefs.0), ts);
    pair.c.choose(1, prefs.1 as i32, ts);
    Ok(pair)
}

// ---------------------------------------------------------------------
// Parameters and descriptions

#[test]
fn presets_match() {
    /// Submenus are entries without parameters, before their own entries.
    fn add(menu: PresetMenu<Params>, all: &mut Vec<(String, String)>) {
        for entry in menu.entries {
            match entry {
                PresetEntry::Preset { title, params } => all.push((title, encode(params))),
                PresetEntry::Submenu { title, menu } => {
                    all.push((title, String::new()));
                    add(menu, all);
                }
            }
        }
    }
    let mut rust = Vec::new();
    add(Loopy::presets(), &mut rust);
    assert_eq!(rust, CGame::loopy().presets());
    assert_eq!(rust.len(), 24);
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    /// Digit runs of at most 9 digits (see flip_parity.rs).
    #[test]
    fn params_decode_encode_validate_match(
        s in prop_oneof![
            "[0-9]{0,9}(x[0-9]{0,9})?(t[0-9]{0,9})?(d[a-z]?)?[a-z ,:-]{0,2}",
            "[0-9]{1,2}(x[0-9]{1,2})?(t[0-9]{1,2})?(d[enth])?",
            "[1-7]x[1-7]t(1[0-8]|[0-9])d[enth]",
        ],
        full: bool,
    ) {
        let c = CGame::loopy();
        let p = decode(&s);
        prop_assert_eq!(Loopy::encode_params(&p, full), c.encode_params(&s, full));
        let rust = Loopy::validate_params(&p, full).map_err(|e| e.message().to_owned());
        if full && p.grid_type == 11 && p.w == 3 && (3..16).contains(&p.h) {
            // No tile ever fits, and C aborts when it makes the puzzle.
            prop_assert_eq!(rust, Err("Width for this grid type is too small".to_owned()));
            prop_assert_eq!(c.validate_params(&s, full), Ok(()));
        } else {
            prop_assert_eq!(rust, c.validate_params(&s, full));
        }
    }
}

/// Any kind of grid, up to some more than its small size.
fn any_params(more: i32) -> impl Strategy<Value = Params> {
    let difficulty = prop::sample::select(DIFFICULTIES.to_vec());
    (0..GRIDS.len(), 0..=more, 0..=more, difficulty).prop_map(|(grid, w, h, difficulty)| Params {
        w: GRIDS[grid].1 + w,
        h: GRIDS[grid].1 + h,
        difficulty,
        grid_type: grid as i32,
    })
}

fn seed() -> impl Strategy<Value = Vec<u8>> {
    prop::collection::vec(any::<u8>(), 0..12)
}

fn check_generated(p: Params, seeds: std::ops::Range<i32>) {
    for seed in seeds {
        let seed = seed.to_string();
        let c = c_desc(&encode(p), seed.as_bytes());
        assert_eq!(rust_desc(p, seed.as_bytes()), c, "{}#{seed}", encode(p));
    }
}

#[test]
fn presets_generate_c_descriptions() {
    for (_, &p) in Loopy::presets().presets() {
        check_generated(p, 0..2);
    }
}

#[test]
fn all_grids_generate_c_descriptions() {
    for (grid, (_, size)) in (0..).zip(GRIDS) {
        for difficulty in DIFFICULTIES {
            let p = Params {
                w: size + 1,
                h: size,
                difficulty,
                grid_type: grid,
            };
            check_generated(p, 0..4);
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(200))]

    #[test]
    fn random_params_generate_c_descriptions(p in any_params(2), seed in seed()) {
        prop_assert_eq!(rust_desc(p, &seed), c_desc(&encode(p), &seed), "{}", encode(p));
    }
}

/// A grid with any clues, a few or many. Some are too large.
fn arbitrary_puzzle() -> impl Strategy<Value = (Params, String)> {
    (any_params(1), seed(), 0.0..1.0_f64)
        .prop_flat_map(|(p, seed, share)| {
            let tiling = GRIDS[p.grid_type as usize].0;
            let mut rng = RandomState::new(&seed);
            let desc = tiling.new_desc(p.w, p.h, &mut rng).expect("a valid size");
            let faces = Grid::new(tiling, p.w, p.h, desc.as_deref()).expect("a valid size");
            let clues: Vec<_> = (faces.faces().iter())
                .map(|face| {
                    let count = face.edges.len();
                    let clue = prop_oneof![40 => 0..count, 1 => 0..36_usize];
                    prop::option::weighted(share, clue)
                })
                .collect();
            (Just(p), Just(desc), clues)
        })
        .prop_map(|(p, desc, clues)| {
            let prefix = desc.map_or_else(String::new, |desc| desc + "_");
            (p, prefix + &write_clues(&clues))
        })
}

fn write_clues(clues: &[Option<usize>]) -> String {
    let mut desc = String::new();
    for run in clues.chunk_by(|a, b| a.is_none() && b.is_none()) {
        match run[0] {
            Some(clue) => {
                desc.push(char::from(b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZ"[clue]));
            }
            None => desc.extend(run.chunks(26).map(|part| (b'`' + part.len() as u8) as char)),
        }
    }
    desc
}

/// A generated puzzle, sometimes with a clue that is one more or less, or gone.
fn generated_puzzle() -> impl Strategy<Value = (Params, String)> {
    let change = prop::option::weighted(0.4, any::<(prop::sample::Index, u8)>());
    (any_params(2), seed(), change).prop_map(|(p, seed, change)| {
        let mut desc = rust_desc(p, &seed);
        if let Some((at, kind)) = change {
            let start = desc.find('_').map_or(0, |at| at + 1);
            let clues: Vec<_> = (desc.bytes().enumerate().skip(start))
                .filter(|(_, c)| c.is_ascii_digit())
                .collect();
            if !clues.is_empty() {
                let (at, clue) = clues[at.index(clues.len())];
                let new = match kind % 3 {
                    0 => 'a',
                    1 if clue < b'9' => char::from(clue + 1),
                    _ if clue > b'0' => char::from(clue - 1),
                    _ => 'a',
                };
                desc.replace_range(at..=at, &new.to_string());
            }
        }
        (p, desc)
    })
}

fn any_puzzle() -> impl Strategy<Value = (Params, String)> {
    prop_oneof![1 => arbitrary_puzzle(), 2 => generated_puzzle()]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1000))]

    /// Those of the grids are in `grid_parity.rs`.
    #[test]
    fn mutated_descriptions_validate_alike(
        (p, desc) in any_puzzle(),
        cut in any::<prop::sample::Index>(),
        edit in 0..7_u8,
        text in prop::sample::select(vec![
            "a", "b", "z", "0", "3", "9", "A", "Z", " ", "zz", "`", "{", "~", "-", "[",
        ]),
    ) {
        let start = desc.find('_').map_or(0, |at| at + 1);
        let (mut prefix, mut desc) = (desc[..start].to_owned(), desc[start..].to_owned());
        let at = cut.index(desc.len() + 1);
        match edit {
            0 => desc.truncate(at),
            1 => desc.insert_str(at, text),
            2 | 3 if at < desc.len() => desc.replace_range(at..=at, text),
            4 if prefix.is_empty() => prefix = "0_".to_owned(),
            5 if prefix.is_empty() => prefix = "_".to_owned(),
            // The grid of triangles is another one without it.
            4 | 5 => prefix.clear(),
            _ => {}
        }
        let desc = prefix + &desc;
        let rust = Loopy::validate_desc(&p, &desc).map_err(|e| e.message().to_owned());
        let valid = rust.is_ok();
        prop_assert_eq!(rust, CGame::loopy().validate_desc(&encode(p), &desc), "{}", desc);
        if valid {
            pair(p, &desc, 32, (true, 0))?;
        }
    }

    #[test]
    fn solver_matches((p, desc) in any_puzzle()) {
        if is_safe_to_solve(p, &desc) {
            pair(p, &desc, 32, (true, 0))?.run(&[Step::Solve])?;
        }
    }
}

// ---------------------------------------------------------------------
// Play

fn input((x, y): (i32, i32), button: i32) -> Step {
    Step::Input { x, y, button }
}

const LEFT: i32 = 0x200;
const MIDDLE: i32 = 0x201;
const RIGHT: i32 = 0x202;
const STYLUS: i32 = 0x800;

/// The middle of each edge, in pixels.
fn middles(p: Params, desc: &str, ts: i32) -> Vec<(i32, i32)> {
    let (grid, _) = grid(p, desc);
    let bounds = grid.bounds();
    let middle = |ends: [i32; 2], start: i32| {
        (ends[0] + ends[1] - 2 * start) * ts / (2 * grid.tile_size()) + ts / 2
    };
    let edges = grid.edges().iter().map(|edge| {
        let ends = edge.dots.map(|dot| &grid[dot]);
        let x = middle(ends.map(|dot| dot.x), bounds.left);
        let y = middle(ends.map(|dot| dot.y), bounds.top);
        (x, y)
    });
    edges.collect()
}

/// The edges in the loop that the solver finds, and the others that it decides.
fn solution(p: Params, desc: &str) -> (Vec<usize>, Vec<usize>) {
    let state = start(p, desc);
    let mv = Loopy::solve(&state, &state, None).expect("always a move");
    let (yes, no): (Vec<_>, Vec<_>) =
        (mv.changes.iter()).partition(|(_, line)| *line == puzzles_games::loopy::Line::Yes);
    let edges = |changes: Vec<&(puzzles_core::grid::EdgeId, _)>| {
        changes.iter().map(|(edge, _)| edge.index()).collect()
    };
    (edges(yes), edges(no))
}

/// A script; groups of steps that belong together.
fn steps(p: Params, desc: &str, ts: i32) -> impl Strategy<Value = Vec<Vec<Step>>> + use<> {
    let is_safe = is_safe_to_solve(p, desc);
    let (yes, no) = solution(p, desc);
    let middles = middles(p, desc, ts);
    let count = middles.len();
    let (w, h) = Loopy::compute_size(&p, ts, &Loopy::new_ui(None));

    let button = prop_oneof![
        8 => prop::sample::select(vec![LEFT, LEFT, RIGHT, RIGHT, MIDDLE]),
        2 => prop::sample::select(vec![LEFT, RIGHT, MIDDLE]).prop_map(|b| b | STYLUS),
        1 => prop::sample::select(vec![LEFT, RIGHT]).prop_map(|b| b | 0x1000),
    ];
    let near = -ts / 4..=ts / 4;
    let click = (
        any::<prop::sample::Index>(),
        near.clone(),
        near,
        button.clone(),
    )
        .prop_map(move |(edge, dx, dy, b)| {
            let (x, y) = middles[edge.index(count)];
            vec![input((x + dx, y + dy), b)]
        });
    let anywhere = ((-ts..w + ts, -ts..h + ts), button).prop_map(|(at, b)| vec![input(at, b)]);
    let other = ((0..w, 0..h), prop_oneof![0x200..=0x20e, 0..0x7f_i32])
        .prop_map(|(at, b)| vec![input(at, b)]);
    // Some of the solution in one move, so that marks and lines come together.
    let part = (
        any::<prop::sample::Index>(),
        1..60_usize,
        0..3_u8,
        any::<bool>(),
    )
        .prop_map(move |(first, most, kind, is_solve)| {
            let (edges, letter) = if kind == 0 { (&yes, 'y') } else { (&no, 'n') };
            let first = first.index(edges.len().max(1));
            let mut text = String::new();
            if is_solve && kind == 1 {
                text.push('S');
            }
            for edge in edges.iter().skip(first).take(most) {
                let _ = write!(text, "{edge}{letter}");
            }
            vec![Step::Execute(text)]
        });
    let raw = prop::collection::vec(
        (0..count + 1, prop::sample::select(vec!['y', 'n', 'u'])),
        0..9,
    )
    .prop_map(|changes| {
        let text = changes.into_iter().map(|(edge, c)| format!("{edge}{c}"));
        vec![Step::Execute(text.collect())]
    });
    let odd = prop::sample::select(vec![
        "",
        "S",
        "SS",
        "y",
        "Sn",
        "0",
        "0z",
        "0y0n",
        "0y;1y",
        "-1y",
        "-0y",
        "+0y",
        " 0y",
        "0 y",
        "00001n",
        "S0y1n",
        "4294967296y",
        "99999y",
        "0Y",
    ])
    .prop_map(|text| vec![Step::Execute(text.to_owned())]);
    let solve = Just(if is_safe {
        vec![Step::Solve]
    } else {
        Vec::new()
    });
    let step = prop_oneof![
        20 => click,
        4 => anywhere,
        2 => other,
        6 => part,
        3 => raw,
        2 => odd,
        1 => solve,
    ];
    prop::collection::vec(step, 0..20)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(1500))]

    #[test]
    fn play_matches(
        (p, desc, tilesize, prefs, steps) in (
            any_puzzle(),
            prop_oneof![3 => 1..=80, 1 => Just(32)],
            (any::<bool>(), 0..3_usize),
        )
            .prop_flat_map(|((p, desc), ts, prefs)| {
                let steps = steps(p, &desc, ts);
                (Just(p), Just(desc), Just(ts), Just(prefs), steps)
            }),
    ) {
        pair(p, &desc, tilesize, prefs)?.run(&steps.concat())?;
    }
}

/// The loop drawn edge by edge, with C's flash, and other lines before the last.
#[test]
fn winning_matches_c() {
    let ts = 32;
    for (grid, (_, size)) in (0..).zip(GRIDS) {
        let p = Params {
            w: size + 1,
            h: size + 1,
            difficulty: Difficulty::Normal,
            grid_type: grid,
        };
        let desc = rust_desc(p, b"win");
        let is_won = |pair: &Pair<Loopy>| Loopy::status(&pair.rust.cur) == GameStatus::Won;
        let (yes, no) = solution(p, &desc);
        let middles = middles(p, &desc, ts);
        let mut pair = pair(p, &desc, ts, (true, 0)).expect("same start");
        let mut click = |edge: usize, button| {
            assert!(!is_won(&pair), "{}", encode(p));
            pair.run(&[input(middles[edge], button)])
                .expect("same play");
            is_won(&pair)
        };
        for &edge in &yes[1..] {
            click(edge, LEFT);
        }
        // Without this one it is the solution.
        click(no[0], LEFT);
        click(yes[0], LEFT);
        assert!(click(no[0], LEFT), "{}", encode(p));
        // It stays won.
        pair.run(&[input(middles[yes[0]], LEFT)])
            .expect("same play");
        assert!(is_won(&pair));
    }
}

// ---------------------------------------------------------------------
// The mid-end

/// C's `CFG_PREFS`.
const PREFS: i32 = 3;

proptest! {
    #![proptest_config(ProptestConfig::with_cases(150))]

    #[test]
    fn midend_play_matches_c(
        seed in seed(),
        p in any_params(1),
        steps in prop::collection::vec(
            (
                (-5..305_i32, -5..305_i32),
                prop_oneof![
                    8 => prop::sample::select(vec![LEFT, RIGHT, MIDDLE]),
                    2 => 0x200..=0x20e_i32,
                    1 => prop::sample::select(vec![0x1a, 0x12, 0x75, 0x72]),
                ],
                any::<bool>(),
            ),
            0..40,
        ),
        prefs in (any::<bool>(), 0..3_usize),
    ) {
        let mut c = CMidend::new(CGame::loopy(), &seed, true);
        let mut r = Midend::<Loopy>::new(&seed, true, MidendOptions::default());
        let mut config = r.get_config(ConfigKind::Prefs).expect("preferences").items;
        let own = config.len() - 2;
        choose(&mut config[own..], prefs);
        let values: Vec<_> = (config.iter())
            .map(|item| match &item.value {
                ConfigValue::Bool(value) => usize::from(*value).to_string(),
                ConfigValue::Choices { selected, .. } => selected.to_string(),
                ConfigValue::String(_) => unreachable!("no text"),
            })
            .collect();
        r.set_config(ConfigKind::Prefs, &config).expect("accepted");
        let values: Vec<&str> = values.iter().map(String::as_str).collect();
        prop_assert_eq!(c.set_config(PREFS, &values), Ok(()));

        c.set_params(&encode(p));
        r.set_params(&p);
        c.new_game();
        r.new_game();
        prop_assert_eq!(c.size(300, 300, true, 1.0), r.size(300, 300, true, 1.0));
        for ((x, y), button, is_stylus) in steps {
            let is_mouse = (0x200..=0x208).contains(&button);
            let raw = if is_mouse && is_stylus { button | STYLUS } else { button };
            r.process_key(x, y, Button::from_raw(raw).expect("a button"));
            c.process_key(x, y, raw);
            let mut frame = RecordingDrawing::default();
            r.force_redraw();
            r.redraw(&mut CColours::new(&mut frame, C_COLOURS));
            prop_assert_eq!(frame.to_string(), c.force_redraw());
        }
        prop_assert_eq!(r.solve().map_err(|e| e.message().to_owned()), c.solve());
        let mut save = Vec::new();
        r.serialise(&mut save).expect("written to memory");
        prop_assert_eq!(
            String::from_utf8_lossy(&save).into_owned(),
            String::from_utf8_lossy(&c.serialise()).into_owned()
        );
        let mut prefs = Vec::new();
        r.save_prefs(&mut prefs).expect("written to memory");
        prop_assert_eq!(prefs, c.save_prefs());
    }
}

#[test]
fn custom_dialog_matches_c() {
    for values in [
        ["6", "5", "0", "0"],
        ["3", "4", "4", "2"],
        ["3", "3", "4", "2"],
        ["1", "1", "8", "0"],
        ["1", "2", "8", "0"],
        ["6", "6", "17", "3"],
        ["5", "6", "16", "3"],
        ["2", "9", "1", "0"],
        ["99999", "99999", "0", "1"],
        [" 7x", "6", "2", "1"],
        ["", "6", "0", "0"],
        ["-1", "6", "0", "0"],
    ] {
        let mut c = CMidend::new(CGame::loopy(), b"dialog", true);
        let mut r = Midend::<Loopy>::new(b"dialog", true, MidendOptions::default());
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
