//! Canvas snapshots: positions of each game drawn by `puzzles-canvas` in
//! the Classic theme, compared with checked-in PNGs (canvas details
//! decision in `docs/porting-plan.md`).
//!
//! These compare Rust with Rust: the C comparison of drawing is the
//! draw-trace oracle test. A pixel passes if every channel is within
//! [`TOLERANCE`] of the snapshot, which absorbs anti-aliasing
//! differences between CPU architectures.
//!
//! To accept new pictures, run with `UPDATE_SNAPSHOTS=1` and review the
//! PNGs in `tests/snapshots/canvas/`. A failing test writes
//! `<name>.new.png` next to the snapshot.

#![cfg(all(
    feature = "blackbox",
    feature = "bridges",
    feature = "cube",
    feature = "dominosa",
    feature = "fifteen",
    feature = "filling",
    feature = "flip",
    feature = "flood",
    feature = "galaxies",
    feature = "guess",
    feature = "inertia",
    feature = "keen",
    feature = "lightup",
    feature = "loopy",
    feature = "magnets",
    feature = "map",
    feature = "mosaic",
    feature = "net",
    feature = "netslide",
    feature = "palisade",
    feature = "pattern",
    feature = "pearl",
    feature = "pegs",
    feature = "range",
    feature = "rect",
    feature = "samegame",
    feature = "signpost",
    feature = "singles",
    feature = "sixteen",
    feature = "slant",
    feature = "solo",
    feature = "tents",
    feature = "towers",
    feature = "tracks",
    feature = "twiddle",
    feature = "undead",
    feature = "untangle",
    feature = "unequal",
    feature = "unruly"
))]

use std::path::PathBuf;

use puzzles_canvas::Canvas;
use puzzles_canvas::tiny_skia::Pixmap;
use puzzles_core::button::{
    Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton, UiAction,
};
use puzzles_core::config::ConfigValue;
use puzzles_core::erased::Puzzle;
use puzzles_core::game::GameStatus;
use puzzles_core::midend::{ConfigKind, MidendOptions};
use puzzles_theme::{ThemeSet, game_key};

/// The largest difference allowed in any channel of any pixel.
const TOLERANCE: u8 = 2;

fn snapshot_path(name: &str, suffix: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/snapshots/canvas")
        .join(format!("{name}{suffix}"))
}

/// Compares `canvas` with the snapshot `name`, or writes it when
/// `UPDATE_SNAPSHOTS` is set.
fn check(name: &str, canvas: &Canvas) {
    let path = snapshot_path(name, ".png");
    let new = snapshot_path(name, ".new.png");
    let actual = canvas.pixmap();
    if std::env::var_os("UPDATE_SNAPSHOTS").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        actual.save_png(&path).unwrap();
        let _ = std::fs::remove_file(&new);
        return;
    }
    let fail = |why: String| -> ! {
        actual.save_png(&new).unwrap();
        panic!(
            "{name}: {why}; wrote {} (UPDATE_SNAPSHOTS=1 accepts it)",
            new.display()
        );
    };
    let Ok(expected) = Pixmap::load_png(&path) else {
        fail(format!("no snapshot at {}", path.display()));
    };
    if (expected.width(), expected.height()) != (actual.width(), actual.height()) {
        fail(format!(
            "size {}×{}, snapshot {}×{}",
            actual.width(),
            actual.height(),
            expected.width(),
            expected.height()
        ));
    }
    let (mut worst, mut differing) = (0, 0);
    for (a, e) in actual.data().iter().zip(expected.data()) {
        let d = a.abs_diff(*e);
        worst = worst.max(d);
        differing += usize::from(d > TOLERANCE);
    }
    if differing > 0 {
        fail(format!(
            "{differing} channel values differ by more than {TOLERANCE} (up to {worst})"
        ));
    }
    let _ = std::fs::remove_file(&new);
}

/// A puzzle and its canvas, sized at the game's tile size.
struct Scene {
    puzzle: Box<dyn Puzzle>,
    canvas: Canvas,
}

impl Scene {
    /// `game` is the name, as in save files ("Flip").
    fn new(game: &str, setup: impl FnOnce(&mut dyn Puzzle), scale: f64) -> Self {
        Self::new_in("classic", game, setup, scale)
    }

    fn new_in(theme: &str, game: &str, setup: impl FnOnce(&mut dyn Puzzle), scale: f64) -> Self {
        let info = puzzles_games::find(game).expect("a game");
        let mut puzzle = info.new_midend(b"canvas", true, MidendOptions::default());
        setup(puzzle.as_mut());
        let (w, h) = puzzle.size(i32::MAX, i32::MAX, false, scale);
        let colours = ThemeSet::builtin()
            .resolve(theme, puzzle.name(), puzzle.palette())
            .expect("built-in themes cover every game");
        let mut canvas = Canvas::new(w as u32, h as u32, &colours).expect("a size");
        puzzle.redraw(&mut canvas);
        Self { puzzle, canvas }
    }

    fn id(game: &str, id: &str) -> Self {
        Self::new(
            game,
            |p| {
                p.game_id(id).expect("a valid ID");
                p.new_game();
            },
            1.0,
        )
    }

    fn icon(game: &str, scale: f64) -> Self {
        Self::icon_in("classic", game, scale)
    }

    fn icon_in(theme: &str, game: &str, scale: f64) -> Self {
        // Upstream's file names are its short names.
        let file = match game {
            "Rectangles" => "rect".to_owned(),
            "Train Tracks" => "tracks".to_owned(),
            _ => game_key(game),
        };
        let path = format!(
            "{}/../../third_party/puzzles-c/icons/{file}.sav",
            env!("CARGO_MANIFEST_DIR"),
        );
        let save = std::fs::read(path).expect("upstream's icon save file");
        Self::new_in(
            theme,
            game,
            |p| p.deserialise(&mut &save[..]).expect("loads"),
            scale,
        )
    }

    /// Sends a button, finishes any animation and redraws.
    fn press(&mut self, x: i32, y: i32, button: Button) -> &mut Self {
        self.puzzle.process_key(x, y, button);
        self.puzzle.stop_anim();
        self.puzzle.redraw(&mut self.canvas);
        self
    }

    fn click(&mut self, x: i32, y: i32) -> &mut Self {
        self.press(x, y, Button::mouse(MouseButton::Left, MouseAction::Press));
        self.press(x, y, Button::mouse(MouseButton::Left, MouseAction::Release))
    }
}

#[test]
fn blackbox() {
    let mut scene = Scene::id("Black Box", "w5h5m3M3#1");
    check("blackbox-start", &scene.canvas);
    // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y), and the
    // arena's first is (1, 1). A laser from above and a marked ball.
    scene.click(32 + 32 * 2, 32).click(32 + 32 * 3, 32 + 32 * 4);
    check("blackbox-after-move", &scene.canvas);
    check("blackbox-icon", &Scene::icon("Black Box", 1.0).canvas);
}

/// Lasers of every kind with one highlighted, marked and locked squares and
/// the button; the cursor everywhere it can be; the laser a check shows; what
/// was wrong, after giving up; and both frames of a win's flash.
#[test]
fn blackbox_marks() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            // Balls at (2, 2) and (5, 4).
            p.game_id("w6h4m2M3:b2cbd7ef706c").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Black Box", setup, 1.0);
        let mouse = |button| Button::mouse(button, MouseAction::Press);
        let at = |x: i32, y: i32| (32 + 32 * x, 32 + 32 * y);
        for (x, y) in [(1, 0), (2, 0), (6, 5), (2, 2), (6, 1)] {
            let (x, y) = at(x, y);
            scene.click(x, y);
        }
        for (x, y) in [(3, 1), (3, 3), (6, 1)] {
            let (x, y) = at(x, y);
            scene.press(x, y, mouse(MouseButton::Right));
        }
        let (x, y) = at(5, 0);
        scene.press(x, y, mouse(MouseButton::Left));
        check(&format!("blackbox-marks-{theme}"), &scene.canvas);
        scene.press(x, y, Button::mouse(MouseButton::Left, MouseAction::Release));

        // From (1, 1), over a square, a ball, a locked square, a laser and
        // the button.
        let mut cursor = |keys: &[CursorKey], on: &str| {
            for &k in keys {
                scene.press(0, 0, Button::cursor(k));
            }
            check(&format!("blackbox-cursor-{on}-{theme}"), &scene.canvas);
        };
        cursor(&[CursorKey::Right], "square");
        cursor(&[CursorKey::Down], "ball");
        cursor(&[CursorKey::Up, CursorKey::Right], "locked");
        cursor(&[CursorKey::Up], "laser");
        cursor(&[CursorKey::Left; 3], "button");

        scene.press(0, 0, Button::cursor(CursorKey::Select));
        check(&format!("blackbox-mistake-{theme}"), &scene.canvas);
        scene.puzzle.solve().expect("always solvable");
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("blackbox-solved-{theme}"), &scene.canvas);

        // Only a win flashes: the balls vanish and come back.
        let mut scene = Scene::new_in(theme, "Black Box", setup, 1.0);
        for (x, y) in [at(2, 2), at(5, 4)] {
            scene.click(x, y);
        }
        let (x, y) = at(0, 0);
        scene.puzzle.process_key(x, y, mouse(MouseButton::Left));
        for frame in ["flash", "won"] {
            scene.puzzle.timer(0.1);
            scene.puzzle.redraw(&mut scene.canvas);
            check(&format!("blackbox-{frame}-{theme}"), &scene.canvas);
            scene.puzzle.timer(0.1);
        }
    }
}

/// Islands three squares apart, with up to four bridges between them.
const BRIDGES: &str = "7x7m4:2b4b3n3b8b3n2bCb1";

fn bridges_scene(theme: &str, id: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(id).expect("a valid ID");
        p.new_game();
    };
    Scene::new_in(theme, "Bridges", setup, scale)
}

fn bridges_mouse(scene: &mut Scene, (x, y): (i32, i32), button: Button) {
    let tilesize = scene.puzzle.tilesize();
    let pixel = |square: i32| tilesize * (square + 1);
    scene.press(pixel(x), pixel(y), button);
}

/// Drags from an island to the square next to it, but doesn't drop yet.
fn bridges_drag(scene: &mut Scene, from: (i32, i32), to: (i32, i32), button: MouseButton) {
    bridges_mouse(scene, from, Button::mouse(button, MouseAction::Press));
    bridges_mouse(scene, to, Button::mouse(button, MouseAction::Drag));
}

fn bridges_drop(scene: &mut Scene, from: (i32, i32), to: (i32, i32), button: MouseButton) {
    bridges_drag(scene, from, to, button);
    bridges_mouse(scene, to, Button::mouse(button, MouseAction::Release));
}

fn bridges_lock(scene: &mut Scene, at: (i32, i32)) {
    for action in [MouseAction::Press, MouseAction::Release] {
        bridges_mouse(scene, at, Button::mouse(MouseButton::Left, action));
    }
}

/// One to four bridges, two of them locked and two too many, crosses, and an
/// island locked without bridges.
fn bridges_played(theme: &str, scale: f64) -> Scene {
    let mut scene = bridges_scene(theme, BRIDGES, scale);
    for (from, to, count) in [
        ((0, 0), (1, 0), 2),
        ((0, 3), (1, 3), 3),
        ((3, 0), (3, 1), 4),
        ((3, 0), (4, 0), 1),
        ((6, 3), (6, 4), 2),
    ] {
        for _ in 0..count {
            bridges_drop(&mut scene, from, to, MouseButton::Left);
        }
    }
    bridges_drop(&mut scene, (3, 3), (4, 3), MouseButton::Right);
    bridges_lock(&mut scene, (0, 0));
    bridges_lock(&mut scene, (3, 6));
    scene
}

#[test]
fn bridges() {
    let mut scene = Scene::id("Bridges", "7x7m2#1");
    check("bridges-start", &scene.canvas);
    scene.press(0, 0, Button::new(ButtonKind::Key('h')));
    check("bridges-solved", &scene.canvas);
    check("bridges-icon", &Scene::icon("Bridges", 1.0).canvas);
}

/// Bridges of every kind, then the places for more with a drag and the cursor.
#[test]
fn bridges_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            let mut scene = bridges_played(theme, scale);
            check(&format!("bridges-{size}looks-{theme}"), &scene.canvas);
            scene.press(0, 0, Button::cursor(CursorKey::Right));
            scene.press(0, 0, Button::new(ButtonKind::Key('g')));
            check(&format!("bridges-{size}cursor-{theme}"), &scene.canvas);
            bridges_drag(&mut scene, (0, 3), (0, 4), MouseButton::Left);
            check(&format!("bridges-{size}drag-{theme}"), &scene.canvas);
        }
    }
}

/// The flash at the end, with a locked island.
#[test]
fn bridges_flash() {
    for theme in ["classic", "light", "dark"] {
        let mut scene = bridges_scene(theme, "3x3m2:2a3e1", 1.0);
        bridges_drop(&mut scene, (2, 0), (2, 1), MouseButton::Left);
        bridges_lock(&mut scene, (2, 2));
        bridges_drop(&mut scene, (0, 0), (1, 0), MouseButton::Left);
        bridges_drag(&mut scene, (0, 0), (1, 0), MouseButton::Left);
        let release = Button::mouse(MouseButton::Left, MouseAction::Release);
        let tilesize = scene.puzzle.tilesize();
        scene.puzzle.process_key(2 * tilesize, tilesize, release);
        scene.puzzle.timer(0.15);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("bridges-flash-{theme}"), &scene.canvas);
    }
}

/// A small puzzle for [`dominosa_played`].
const DOMINOSA: &str = "3dt:30101212233123012030";

/// Clicks on a point given in steps of half a square from the middle of the first
/// square, so between two squares if one coordinate is odd.
fn dominosa_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let pixel = |half: i32| ts * 3 / 4 + ts / 2 + half * ts / 2;
    // Left of or above an edge, in the square before it.
    let (x, y) = (pixel(x) - x % 2, pixel(y) - y % 2);
    scene.press(x, y, Button::mouse(button, MouseAction::Press));
}

/// Dominoes, two of them the same (2-1), and lines. There are ones and twos on
/// plain and on repeated dominoes, and on bare squares.
fn dominosa_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(DOMINOSA).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Dominosa", setup, scale);
    for at in [(1, 0), (5, 0), (8, 1), (1, 2), (3, 4), (3, 6)] {
        dominosa_click(&mut scene, at, MouseButton::Left);
    }
    for at in [(6, 3), (7, 4), (7, 6), (8, 5)] {
        dominosa_click(&mut scene, at, MouseButton::Right);
    }
    scene
}

#[test]
fn dominosa() {
    let mut scene = Scene::id("Dominosa", "6db#1");
    check("dominosa-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("dominosa-solved", &scene.canvas);
    check("dominosa-icon", &Scene::icon("Dominosa", 1.0).canvas);
}

/// Dominoes and lines, then with highlighted numbers and the cursor in each
/// kind of place.
#[test]
fn dominosa_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            let name = |look: &str| format!("dominosa-{size}{look}-{theme}");
            let mut scene = dominosa_played(theme, scale);
            check(&name("looks"), &scene.canvas);
            for number in ['1', '2'] {
                scene.press(0, 0, Button::new(ButtonKind::Key(number)));
            }
            scene.press(0, 0, Button::cursor(CursorKey::Right));
            check(&name("cursor"), &scene.canvas);
            for key in [
                CursorKey::Down,
                CursorKey::Down,
                CursorKey::Down,
                CursorKey::Down,
            ] {
                scene.press(0, 0, Button::cursor(key));
            }
            for _ in 0..6 {
                scene.press(0, 0, Button::cursor(CursorKey::Right));
            }
            check(&name("cursor-bare"), &scene.canvas);
        }
    }
}

/// The start of a puzzle, some squares filled in and upstream's icon.
#[test]
fn filling() {
    let mut scene = Scene::id("Filling", "9x7#1");
    check("filling-start", &scene.canvas);
    // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y). The first
    // two squares get the 2 they can't have, as there is a 5 beside them.
    scene.click(32, 32).press(64, 32, FILLING_DRAG);
    scene.press(0, 0, Button::key('2'));
    check("filling-after-move", &scene.canvas);
    check("filling-icon", &Scene::icon("Filling", 1.0).canvas);
}

const FILLING_DRAG: Button = Button::mouse(MouseButton::Left, MouseAction::Drag);

/// Clues and the player's numbers in regions that are right, too small, too
/// large and without room, selected squares, and the cursor on each kind. At
/// 128 pixels a tile, lines are wider than C's.
#[test]
fn filling_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale, tilesize) in [("", 1.0, 32), ("large-", 4.0, 128)] {
            let mut scene = filling_marks(theme, scale);
            assert_eq!(scene.puzzle.tilesize(), tilesize);
            check(&format!("filling-{size}marks-{theme}"), &scene.canvas);
            let (right, down) = (CursorKey::Right, CursorKey::Down);
            for (keys, on) in [
                (vec![right], "complete"),
                (vec![right, right], "selected"),
                (vec![down], "wrong"),
                (vec![down], "clue"),
            ] {
                for key in keys {
                    scene.press(0, 0, Button::cursor(key));
                }
                check(&format!("filling-{size}cursor-{on}-{theme}"), &scene.canvas);
            }
        }
    }
}

fn filling_marks(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id("6x4:2a3c14c2c5b11c3").expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Filling", setup, scale);
    let tilesize = scene.puzzle.tilesize();
    let at = |n: i32| tilesize * n + tilesize;
    let numbers = ["-2-3--", "---22-", "-4---3", "------"];
    for (y, row) in (0..).zip(numbers) {
        for (x, c) in (0..).zip(row.chars()) {
            if c != '-' {
                scene.click(at(x), at(y));
                scene.press(0, 0, Button::key(c));
            }
        }
    }
    scene.click(at(3), at(0));
    for (x, y) in [(4, 0), (5, 0)] {
        scene.press(at(x), at(y), FILLING_DRAG);
    }
    scene
}

/// A frame of the flash, which only shows the numbers and the borders, and
/// the picture it leaves.
#[test]
fn filling_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x3#1").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Filling", setup, 1.0);
        for (y, row) in (0..).zip(["2244", "3344", "3122"]) {
            for (x, c) in (0..).zip(row.chars()) {
                scene.click(32 * x + 32, 32 * y + 32);
                // Without ending the flash.
                scene.puzzle.process_key(0, 0, Button::key(c));
            }
        }
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("filling-flash-{theme}"), &scene.canvas);
        scene.puzzle.timer(1.0);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("filling-won-{theme}"), &scene.canvas);
    }
}

/// Drawing only what changed leaves the picture that drawing everything
/// gives: nothing of a selection, a border, the cursor or the flash stays
/// behind.
#[test]
fn filling_leaves_nothing_behind() {
    // 32, 64, 144 and 240 pixels a tile.
    for (theme, scale) in ["classic", "light", "dark"]
        .into_iter()
        .flat_map(|theme| [1.0, 2.0, 4.5, 7.5].map(|scale| (theme, scale)))
    {
        let mut scene = filling_marks(theme, scale);
        let script = [
            Button::cursor(CursorKey::Right),
            Button::key('2'),
            Button::cursor(CursorKey::Right),
            Button::cursor(CursorKey::Select),
            Button::cursor(CursorKey::Down),
            Button::cursor(CursorKey::Left),
            Button::key('4'),
            Button::cursor(CursorKey::Select2),
            Button::key('u'),
            Button::cursor(CursorKey::Right),
            Button::cursor(CursorKey::Select2),
            Button::key('\u{1b}'),
            Button::cursor(CursorKey::Down),
            Button::key('1'),
        ];
        for (i, button) in script.into_iter().cycle().take(40).enumerate() {
            if i == 38 {
                scene.puzzle.solve().expect("Solve never fails");
            }
            scene.press(0, 0, button);

            let colours = ThemeSet::builtin()
                .resolve(theme, "Filling", scene.puzzle.palette())
                .expect("built-in themes cover every game");
            let (w, h) = (scene.canvas.width(), scene.canvas.height());
            let mut fresh = Canvas::new(w, h, &colours).expect("a size");
            scene.puzzle.force_redraw();
            scene.puzzle.redraw(&mut fresh);
            let same = scene.canvas.pixmap().data() == fresh.pixmap().data();
            assert!(same, "{theme}, step {i} at scale {scale}");
        }
    }
}

#[test]
fn flip() {
    let mut scene = Scene::id("Flip", "5x5c#1");
    check("flip-start", &scene.canvas);
    scene.click(48, 48);
    check("flip-after-click", &scene.canvas);
}

#[test]
fn cube() {
    let mut scene = Scene::id("Cube", "c4x4#1");
    check("cube-start", &scene.canvas);
    for key in [CursorKey::Down, CursorKey::Right] {
        scene.press(0, 0, Button::cursor(key));
    }
    check("cube-after-move", &scene.canvas);
    check("cube-icon", &Scene::icon("Cube", 1.0).canvas);
}

/// Lines get wider with the grid: twice as wide at 96 pixels a square and
/// three times at 144. Unlike the other Cube pictures, these don't match C,
/// whose lines are one pixel wide at every size.
#[test]
fn cube_large() {
    for theme in ["classic", "light", "dark"] {
        for (name, id, scale) in [
            ("large", "c4x4:6A31,5", 2.0),
            ("large-triangles", "o2x2:F00F00,9", 2.0),
            ("larger", "t1x2:0498,3", 3.0),
        ] {
            let setup = |p: &mut dyn Puzzle| {
                p.game_id(id).expect("a valid ID");
                p.new_game();
            };
            let mut scene = Scene::new_in(theme, "Cube", setup, scale);
            scene.press(0, 0, Button::cursor(CursorKey::Right));
            check(&format!("cube-{name}-{theme}"), &scene.canvas);
        }
    }
}

/// Every solid with blue and white faces, and the cube halfway through a
/// roll.
#[test]
fn cube_solids() {
    let moves = [
        CursorKey::Left,
        CursorKey::Right,
        CursorKey::Up,
        CursorKey::Down,
    ];
    for theme in ["classic", "light", "dark"] {
        for (solid, id, keys) in [
            ("tetrahedron", "t1x2:0498,3", "13"),
            ("cube", "c4x4:6A31,0", "1331"),
            ("octahedron", "o2x2:F00F00,9", "011031"),
            ("icosahedron", "i3x3:F0F0F0F0F0F0F0,20", "0110313011"),
        ] {
            let setup = |p: &mut dyn Puzzle| {
                p.game_id(id).expect("a valid ID");
                p.new_game();
            };
            let mut scene = Scene::new_in(theme, "Cube", setup, 1.0);
            for key in keys.chars().filter_map(|c| c.to_digit(10)) {
                scene.press(0, 0, Button::cursor(moves[key as usize]));
            }
            check(&format!("cube-{solid}-{theme}"), &scene.canvas);
            if solid == "cube" {
                scene
                    .puzzle
                    .process_key(0, 0, Button::cursor(CursorKey::Down));
                scene.puzzle.timer(0.06);
                scene.puzzle.redraw(&mut scene.canvas);
                check(&format!("cube-rolling-{theme}"), &scene.canvas);
            }
        }
    }
}

#[test]
fn fifteen() {
    let mut scene = Scene::id("Fifteen", "4x4#1");
    check("fifteen-start", &scene.canvas);
    scene.press(0, 0, Button::cursor(CursorKey::Left));
    check("fifteen-after-move", &scene.canvas);
    check("fifteen-icon-2x", &Scene::icon("Fifteen", 2.0).canvas);
}

#[test]
fn flood() {
    let mut scene = Scene::id("Flood", "6x6c6m2#1");
    check("flood-start", &scene.canvas);
    // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
    scene.click(16 + 32 * 5 + 16, 32);
    check("flood-after-move", &scene.canvas);
    check("flood-icon", &Scene::icon("Flood", 1.0).canvas);
}

/// All ten colours, with the cursor and the dots of a solution's next move,
/// then the squares blacked out after running out of moves.
#[test]
fn flood_marks() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("5x4c10:01234156781789023456,1")
                .expect("a valid ID");
            p.new_game();
            p.solve().expect("a solution");
        };
        let mut scene = Scene::new_in(theme, "Flood", setup, 1.0);
        scene.press(0, 0, Button::cursor(CursorKey::Right));
        scene.press(0, 0, Button::cursor(CursorKey::Right));
        check(&format!("flood-marks-{theme}"), &scene.canvas);
        scene
            .puzzle
            .process_key(0, 0, Button::cursor(CursorKey::Select2));
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("flood-lost-{theme}"), &scene.canvas);
    }
}

/// Sends a button at a point given in halves of a square.
fn galaxies_press(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton, action: MouseAction) {
    let ts = scene.puzzle.tilesize();
    let pixel = |x: i32| ts + x * ts / 2;
    scene.press(pixel(x), pixel(y), Button::mouse(button, action));
}

/// Dots of both colours, two finished white regions and a black one, and arrows.
fn galaxies_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id("6x4:IDcxcDuf").expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Galaxies", setup, scale);
    for edge in [
        // The black region, and the white ones.
        &[(4, 1), (4, 3), (1, 4), (3, 4)][..],
        &[(6, 1), (6, 3), (5, 4)],
        &[(9, 2), (11, 2), (9, 6), (11, 6), (8, 3), (8, 5)],
    ]
    .concat()
    {
        galaxies_press(&mut scene, edge, MouseButton::Left, MouseAction::Press);
    }
    for (dot, square) in [((9, 1), (7, 1)), ((3, 5), (1, 5)), ((8, 7), (5, 7))] {
        galaxies_press(&mut scene, dot, MouseButton::Right, MouseAction::Press);
        galaxies_press(&mut scene, square, MouseButton::Right, MouseAction::Release);
    }
    scene
}

#[test]
fn galaxies() {
    let mut scene = Scene::id("Galaxies", "7x7dn#1");
    check("galaxies-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("galaxies-solved", &scene.canvas);
    check("galaxies-icon", &Scene::icon("Galaxies", 1.0).canvas);
}

/// Lines, finished regions and arrows, an arrow being dragged, and the cursor on
/// each kind of place.
#[test]
fn galaxies_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 4.0)] {
            let name = |look: &str| format!("galaxies-{size}{look}-{theme}");
            let mut scene = galaxies_played(theme, scale);
            check(&name("looks"), &scene.canvas);
            // The arrow is over the black region, and its opposite outside.
            let (dot, from) = ((5, 2), (2, 3));
            galaxies_press(&mut scene, dot, MouseButton::Right, MouseAction::Press);
            galaxies_press(&mut scene, from, MouseButton::Right, MouseAction::Drag);
            check(&name("drag"), &scene.canvas);
            galaxies_press(&mut scene, dot, MouseButton::Right, MouseAction::Release);

            // Each from the one before, the first from the top left square.
            for (look, right, down) in [
                ("cursor-black-region", 0, 0),
                ("cursor-black-dot", 1, 1),
                ("cursor-white-dot", 3, 0),
                ("cursor-edge", 2, 0),
                ("cursor-arrow", 0, -1),
            ] {
                let keys = [
                    (right, CursorKey::Right),
                    (down, CursorKey::Down),
                    (-down, CursorKey::Up),
                ];
                if (right, down) == (0, 0) {
                    scene.press(0, 0, Button::cursor(CursorKey::Select));
                }
                for (times, key) in keys {
                    for _ in 0..times.max(0) {
                        scene.press(0, 0, Button::cursor(key));
                    }
                }
                check(&name(look), &scene.canvas);
            }
        }
    }
}

#[test]
fn guess() {
    // Upstream's icon: a finished game with marked guesses.
    check("guess-icon", &Scene::icon("Guess", 1.0).canvas);
    let mut scene = Scene::id("Guess", "c6p4g10Bm#1");
    scene.press(0, 0, Button::key('h'));
    check("guess-hint", &scene.canvas);
    // Drag the first colour (a blitter saves what is under the peg).
    let before = scene.canvas.pixmap().clone();
    scene.press(
        31,
        121,
        Button::mouse(MouseButton::Left, MouseAction::Press),
    );
    scene.press(
        150,
        260,
        Button::mouse(MouseButton::Left, MouseAction::Drag),
    );
    assert_ne!(scene.canvas.pixmap(), &before, "the peg follows the mouse");
    check("guess-dragging", &scene.canvas);
    // Dropping it restores the background under the peg.
    scene.press(
        150,
        260,
        Button::mouse(MouseButton::Left, MouseAction::Release),
    );
    check("guess-dropped", &scene.canvas);
    // Labels: text on every peg.
    scene.press(0, 0, Button::key('l'));
    check("guess-labels", &scene.canvas);
}

/// A grid with every kind of square, a gem within reach to the right of the
/// ball, and a mine below it.
const INERTIA_BOARD: &str = "6x4:bSggswbbwgmbsmbbgbgbwbbs";

#[test]
fn inertia() {
    let mut scene = Scene::id("Inertia", "10x8#1");
    check("inertia-start", &scene.canvas);
    for key in [CursorKey::Down, CursorKey::Right] {
        scene.press(0, 0, Button::cursor(key));
    }
    check("inertia-after-move", &scene.canvas);
    check("inertia-icon", &Scene::icon("Inertia", 1.0).canvas);
}

/// Lines get wider with the squares: twice as wide at 64 pixels a square,
/// and three times at 128. Unlike the other Inertia pictures, these don't
/// match C, whose lines are one pixel wide at every size.
#[test]
fn inertia_large() {
    for theme in ["classic", "light", "dark"] {
        for (name, scale) in [("large", 2.0), ("larger", 4.0)] {
            let setup = |p: &mut dyn Puzzle| {
                p.game_id(INERTIA_BOARD).expect("a valid ID");
                p.new_game();
            };
            let mut scene = Scene::new_in(theme, "Inertia", setup, scale);
            scene.puzzle.solve().expect("solvable");
            scene.puzzle.redraw(&mut scene.canvas);
            check(&format!("inertia-{name}-{theme}"), &scene.canvas);
        }
    }
}

/// Drawing only what changed leaves the picture that drawing everything
/// gives, with lines of every width: the ball takes its trail with it.
#[test]
fn inertia_leaves_nothing_behind() {
    let select = Button::cursor(CursorKey::Select);
    let keys = [
        select,
        select,
        // Onto a mine and back.
        Button::cursor(CursorKey::Right),
        Button::key('u'),
        select,
        select,
        Button::cursor(CursorKey::Up),
        select,
        select,
        select,
        select,
        select,
    ];
    // 32, 64, 128 and 224 pixels a square.
    for (theme, scale) in ["classic", "light", "dark"]
        .into_iter()
        .flat_map(|theme| [1.0, 2.0, 4.0, 7.0].map(|scale| (theme, scale)))
    {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id(INERTIA_BOARD).expect("a valid ID");
            p.new_game();
            p.solve().expect("solvable");
        };
        let colours = |puzzle: &dyn Puzzle| {
            ThemeSet::builtin()
                .resolve(theme, "Inertia", puzzle.palette())
                .expect("built-in themes cover every game")
        };
        let mut scene = Scene::new_in(theme, "Inertia", setup, scale);
        // Plays the same moves, and is drawn from nothing after each.
        let mut fresh = Scene::new_in(theme, "Inertia", setup, scale);
        for (i, key) in keys.into_iter().enumerate() {
            scene.puzzle.process_key(0, 0, key);
            // Frames in the middle of the move and of a flash.
            for _ in 0..8 {
                scene.puzzle.timer(0.05);
                scene.puzzle.redraw(&mut scene.canvas);
            }
            scene.puzzle.stop_anim();
            scene.puzzle.redraw(&mut scene.canvas);

            fresh.puzzle.process_key(0, 0, key);
            fresh.puzzle.stop_anim();
            let (w, h) = (fresh.canvas.width(), fresh.canvas.height());
            let colours = colours(fresh.puzzle.as_ref());
            fresh.canvas = Canvas::new(w, h, &colours).expect("a size");
            fresh.puzzle.force_redraw();
            fresh.puzzle.redraw(&mut fresh.canvas);
            assert!(
                scene.canvas.pixmap().data() == fresh.canvas.pixmap().data(),
                "{theme} at scale {scale}, after key {i}"
            );
        }
        // The keys went through all of it.
        assert_eq!(scene.puzzle.status_text(), "Auto-solved.   Deaths: 1");
    }
}

/// Every kind of square, with the arrow of a solution and in the middle of a
/// move; dead; and both flashes.
#[test]
fn inertia_looks() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id(INERTIA_BOARD).expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Inertia", setup, 1.0);
        scene.puzzle.solve().expect("solvable");
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("inertia-hint-{theme}"), &scene.canvas);

        let mut scene = Scene::new_in(theme, "Inertia", setup, 1.0);
        scene
            .puzzle
            .process_key(0, 0, Button::cursor(CursorKey::Right));
        scene.puzzle.timer(0.09);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("inertia-moving-{theme}"), &scene.canvas);

        let mut scene = Scene::new_in(theme, "Inertia", setup, 1.0);
        scene
            .puzzle
            .process_key(0, 0, Button::cursor(CursorKey::Down));
        // To the end of the move and into the flash, which starts with it.
        scene.puzzle.timer(0.25);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("inertia-died-{theme}"), &scene.canvas);
        scene.puzzle.timer(1.0);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("inertia-dead-{theme}"), &scene.canvas);

        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x2:Sbgswmbb").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Inertia", setup, 1.0);
        scene
            .puzzle
            .process_key(0, 0, Button::cursor(CursorKey::Right));
        scene.puzzle.timer(0.25);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("inertia-won-{theme}"), &scene.canvas);
    }
}

/// All four kinds of clues. The solution starts with 41325 and 25134.
const KEEN: &str = "5:a_3a_aa_3a5_aa_b__b__,a5a9s1m60m60s3s2m40d2a6";

/// Right and wrong numbers and clues, and pencil marks.
fn keen_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(KEEN).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Keen", setup, scale);
    for (at, button, keys) in [
        ((0, 0), MouseButton::Left, "4"),
        ((1, 0), MouseButton::Left, "1"),
        // The second 4 in the row, and a wrong difference.
        ((3, 0), MouseButton::Left, "4"),
        ((3, 1), MouseButton::Left, "1"),
        ((4, 1), MouseButton::Left, "3"),
        // Next to a clue, and in a square without one.
        ((0, 1), MouseButton::Right, "2"),
        ((0, 1), MouseButton::Right, "3"),
        ((0, 1), MouseButton::Right, "5"),
        ((1, 2), MouseButton::Right, "2"),
        ((1, 2), MouseButton::Right, "3"),
        ((1, 2), MouseButton::Right, "4"),
        ((1, 2), MouseButton::Right, "5"),
        ((2, 2), MouseButton::Right, "1"),
        ((2, 2), MouseButton::Right, "2"),
        ((2, 2), MouseButton::Right, "4"),
        ((2, 2), MouseButton::Right, "5"),
    ] {
        keen_click(&mut scene, at, button);
        for key in keys.chars() {
            scene.press(0, 0, Button::key(key));
        }
    }
    scene
}

/// Clicks on a square.
fn keen_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let middle = |v: i32| ts / 2 + ts * v + ts / 2;
    let button = Button::mouse(button, MouseAction::Press);
    scene.press(middle(x), middle(y), button);
}

#[test]
fn keen() {
    let mut scene = Scene::id("Keen", "6dn#1");
    check("keen-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("keen-solved", &scene.canvas);
    check("keen-icon", &Scene::icon("Keen", 1.0).canvas);
    // Without signs.
    check("keen-products", &Scene::id("Keen", "5dem#1").canvas);
}

/// Squares selected for a number and for pencil marks.
#[test]
fn keen_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 2.0)] {
            let name = |look: &str| format!("keen-{size}{look}-{theme}");
            let mut scene = keen_played(theme, scale);
            keen_click(&mut scene, (3, 0), MouseButton::Left);
            check(&name("looks"), &scene.canvas);
            keen_click(&mut scene, (0, 1), MouseButton::Right);
            check(&name("pencil"), &scene.canvas);
        }
    }
}

/// A frame of the flash.
#[test]
fn keen_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            // One block for each row.
            p.game_id("3:f_6,a6m6n").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Keen", setup, 1.0);
        for (y, row) in (0..).zip(["123", "231", "312"]) {
            for (x, key) in (0..).zip(row.chars()) {
                keen_click(&mut scene, (x, y), MouseButton::Left);
                scene.puzzle.process_key(0, 0, Button::key(key));
            }
        }
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // The first of three parts of 0.4 seconds.
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("keen-flash-{theme}"), &scene.canvas);
    }
}

/// Numbers that can be right, wrong or missing.
const LIGHTUP: &str = "6x5:c1c2h0cBd3d";

/// Lights, two of them in line; marks on lit and on dark squares; and numbers
/// with too many lights or no room for enough.
fn lightup_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(LIGHTUP).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Light Up", setup, scale);
    for (at, button) in [
        ((2, 0), MouseButton::Left),
        ((5, 0), MouseButton::Left),
        ((5, 3), MouseButton::Left),
        ((4, 1), MouseButton::Left),
        ((1, 0), MouseButton::Right),
        ((0, 2), MouseButton::Right),
        ((0, 4), MouseButton::Right),
    ] {
        lightup_click(&mut scene, at, button);
    }
    scene
}

fn lightup_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let button = Button::mouse(button, MouseAction::Press);
    scene.press(ts * (x + 1), ts * (y + 1), button);
}

#[test]
fn lightup() {
    let mut scene = Scene::id("Light Up", "7x7b20s4d1#1");
    check("lightup-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("lightup-solved", &scene.canvas);
    check("lightup-icon", &Scene::icon("Light Up", 1.0).canvas);
}

/// Squares of every kind, with the cursor on a lit, a dark and a black one and on
/// a light.
#[test]
fn lightup_looks() {
    use CursorKey::{Down, Left, Right};
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            let name = |look: &str| format!("lightup-{size}{look}-{theme}");
            let mut scene = lightup_played(theme, scale);
            check(&name("looks"), &scene.canvas);
            // From the top left corner.
            let mut cursor = |keys: &[CursorKey], on: &str| {
                for &key in keys {
                    scene.press(0, 0, Button::cursor(key));
                }
                check(&name(&format!("cursor-{on}")), &scene.canvas);
            };
            cursor(&[Right, Left], "lit");
            cursor(&[Right, Right], "light");
            cursor(&[Down, Down, Right], "dark");
            cursor(&[Right], "black");
        }
    }
}

/// A frame of the flash.
#[test]
fn lightup_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("3x3:a2c1c").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Light Up", setup, 1.0);
        for at in [(0, 0), (2, 0), (1, 2)] {
            let ts = scene.puzzle.tilesize();
            let button = Button::mouse(MouseButton::Left, MouseAction::Press);
            let (x, y) = (ts * (at.0 + 1), ts * (at.1 + 1));
            scene.puzzle.process_key(x, y, button);
        }
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // Lit squares are grey for the first third of 0.3 seconds.
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("lightup-flash-{theme}"), &scene.canvas);
    }
}

/// Dominoes in both directions, and a square without one.
const MAGNETS: &str = "5x5de:11021,20210,1.201,11120,LRLRTTTLRBBB*LRLRTTTLRBBB";

/// Magnets, neutral and marked dominoes, equal poles that touch, and numbers that
/// are ticked off or wrong.
fn magnets_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(MAGNETS).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Magnets", setup, scale);
    for (at, button, times) in [
        ((0, 0), MouseButton::Left, 1),
        ((0, 1), MouseButton::Left, 1),
        ((1, 1), MouseButton::Left, 2),
        ((4, 0), MouseButton::Right, 1),
        ((3, 2), MouseButton::Right, 2),
        ((0, 3), MouseButton::Right, 1),
        ((1, 4), MouseButton::Left, 2),
        // Numbers above and to the right.
        ((4, -1), MouseButton::Left, 1),
        ((5, 0), MouseButton::Left, 1),
    ] {
        for _ in 0..times {
            magnets_click(&mut scene, at, button);
        }
    }
    scene
}

fn magnets_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let middle = |x: i32| ts * (x + 1) + ts / 8 + ts / 2;
    scene.press(
        middle(x),
        middle(y),
        Button::mouse(button, MouseAction::Press),
    );
}

const LOOPY: &str = "7x7t0de:b32b33c2d33a232222b2f2a3a1203a3b3b";

fn loopy_scene(theme: &str, id: &str, scale: f64, shows_no_lines: bool) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        let prefs = format!("draw-faint-lines={shows_no_lines}\n");
        p.load_prefs(&mut prefs.as_bytes()).expect("valid");
        p.game_id(id).expect("a valid ID");
        p.new_game();
    };
    Scene::new_in(theme, "Loopy", setup, scale)
}

/// Clicks edges of squares, by the column and row of the dot at their left or upper end.
fn loopy_click(scene: &mut Scene, button: MouseButton, across: &[(i32, i32)], down: &[(i32, i32)]) {
    let tile = scene.puzzle.tilesize();
    let press = Button::mouse(button, MouseAction::Press);
    for &(x, y) in across {
        scene.press(tile * (x + 1), tile / 2 + tile * y, press);
    }
    for &(x, y) in down {
        scene.press(tile / 2 + tile * x, tile * (y + 1), press);
    }
}

/// Right and wrong clues, edges without a line, a dot with three lines, and a loop that is
/// too short.
fn loopy_played(theme: &str, scale: f64, shows_no_lines: bool) -> Scene {
    let mut scene = loopy_scene(theme, LOOPY, scale, shows_no_lines);
    let (left, right) = (MouseButton::Left, MouseButton::Right);
    // Around a clue of 3, which is then right, and one with too many lines.
    loopy_click(&mut scene, left, &[(2, 0), (2, 1)], &[(2, 0)]);
    loopy_click(&mut scene, right, &[(1, 0)], &[(3, 0), (2, 1)]);
    loopy_click(&mut scene, left, &[(0, 6), (0, 7)], &[(0, 6), (1, 6)]);
    loopy_click(
        &mut scene,
        left,
        &[(4, 4), (5, 4), (4, 5)],
        &[(5, 3), (5, 4)],
    );
    loopy_click(
        &mut scene,
        right,
        &[(0, 3), (1, 3), (0, 4)],
        &[(1, 3), (2, 3)],
    );
    scene
}

#[test]
fn loopy() {
    let mut scene = Scene::id("Loopy", "7x7t0de#1");
    check("loopy-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("loopy-solved", &scene.canvas);
    check("loopy-icon", &Scene::icon("Loopy", 1.0).canvas);
}

#[test]
fn loopy_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 2.0)] {
            let scene = loopy_played(theme, scale, true);
            check(&format!("loopy-{size}{theme}"), &scene.canvas);
        }
        let scene = loopy_played(theme, 1.0, false);
        check(&format!("loopy-hidden-{theme}"), &scene.canvas);
    }
}

/// A frame of the flash.
#[test]
fn loopy_flash() {
    for theme in ["classic", "light", "dark"] {
        // Every edge of the loop, as the solver finds it.
        let mut scene = loopy_scene(theme, LOOPY, 1.0, true);
        scene.puzzle.solve().expect("always solvable");
        let text = scene.puzzle.text_format().expect("squares");
        let mut scene = loopy_scene(theme, LOOPY, 1.0, true);
        for (row, line) in (0..).zip(text.lines()) {
            for (column, c) in (0..).zip(line.chars()) {
                match c {
                    '-' => {
                        let edge = (column / 2, row / 2);
                        loopy_click(&mut scene, MouseButton::Left, &[edge], &[]);
                    }
                    '|' => {
                        let edge = (column / 2, row / 2);
                        loopy_click(&mut scene, MouseButton::Left, &[], &[edge]);
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // In the first third of half a second.
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("loopy-flash-{theme}"), &scene.canvas);
    }
}

/// Every kind of grid.
#[test]
fn loopy_grids() {
    for (grid, id) in [
        ("triangular", "5x4t1de"),
        ("honeycomb", "4x3t2de"),
        ("snub-square", "4x3t3de"),
        ("cairo", "4x4t4de"),
        ("great-hexagonal", "4x3t5de"),
        ("octagonal", "4x3t6de"),
        ("kites", "3x3t7de"),
        ("floret", "3x2t8de"),
        ("dodecagonal", "3x2t9de"),
        ("great-dodecagonal", "3x2t10de"),
        ("penrose-kites", "7x6t11de"),
        ("penrose-rhombs", "7x6t12de"),
        ("great-great-dodecagonal", "3x2t13de"),
        ("kagome", "4x3t14de"),
        ("compass-dodecagonal", "3x3t15de"),
        ("hats", "7x6t16de"),
        ("spectres", "7x6t17de"),
    ] {
        for theme in ["light", "dark"] {
            let mut scene = loopy_scene(theme, &format!("{id}#1"), 1.0, true);
            scene.puzzle.solve().expect("always solvable");
            scene.puzzle.redraw(&mut scene.canvas);
            check(&format!("loopy-{grid}-{theme}"), &scene.canvas);
        }
    }
}

#[test]
fn magnets() {
    let mut scene = Scene::id("Magnets", "6x5dt#1");
    check("magnets-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("magnets-solved", &scene.canvas);
    check("magnets-icon", &Scene::icon("Magnets", 1.0).canvas);
}

/// Dominoes of every kind, with the cursor on each.
#[test]
fn magnets_looks() {
    use CursorKey::{Down, Left, Right};
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            let name = |look: &str| format!("magnets-{size}{look}-{theme}");
            let mut scene = magnets_played(theme, scale);
            check(&name("looks"), &scene.canvas);
            // From the top left corner.
            let mut cursor = |keys: &[CursorKey], on: &str| {
                for &key in keys {
                    scene.press(0, 0, Button::cursor(key));
                }
                check(&name(&format!("cursor-{on}")), &scene.canvas);
            };
            cursor(&[Right, Left], "error");
            cursor(&[Right], "pole");
            cursor(&[Right], "empty");
            cursor(&[Right, Right], "neutral");
            cursor(&[Down, Down], "mark");
        }
    }
}

/// A frame of the flash.
#[test]
fn magnets_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("3x2de:110,11,110,11,LRTLRB").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Magnets", setup, 1.0);
        magnets_click(&mut scene, (0, 0), MouseButton::Left);
        magnets_click(&mut scene, (2, 0), MouseButton::Right);
        magnets_click(&mut scene, (1, 1), MouseButton::Left);
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // Dominoes are smaller from 0.14 to 0.28 seconds.
        scene.puzzle.timer(0.2);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("magnets-flash-{theme}"), &scene.canvas);
    }
}

/// 14 regions, of which 3, 4, 6, 10 and 11 have no colour.
const MAP: &str = "9x7n14:bcaacacabbagbbafbacaacbbbcaaidaaaaaaacaaaabbfbaaaacaaab,231b2a312b00";

fn map_scene(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(MAP).expect("a valid ID");
        p.new_game();
    };
    Scene::new_in(theme, "Map", setup, scale)
}

/// Drags from a square to another, but doesn't drop yet.
fn map_drag(scene: &mut Scene, from: (i32, i32), to: (i32, i32), button: MouseButton) {
    for (at, action) in [(from, MouseAction::Press), (to, MouseAction::Drag)] {
        map_mouse(scene, at, Button::mouse(button, action));
    }
}

fn map_drop(scene: &mut Scene, from: (i32, i32), to: (i32, i32), button: MouseButton) {
    map_drag(scene, from, to, button);
    map_mouse(scene, to, Button::mouse(button, MouseAction::Release));
}

fn map_mouse(scene: &mut Scene, (x, y): (i32, i32), button: Button) {
    let tilesize = scene.puzzle.tilesize();
    let pixel = |square: i32| tilesize * (square + 1) + tilesize / 2;
    scene.press(pixel(x), pixel(y), button);
}

/// A square in a region of each colour, from 0 to 3.
const MAP_COLOURED: [(i32, i32); 4] = [(8, 6), (8, 3), (8, 0), (0, 3)];

#[test]
fn map() {
    let mut scene = map_scene("classic", 1.0);
    check("map-start", &scene.canvas);
    map_drop(&mut scene, MAP_COLOURED[1], (4, 0), MouseButton::Left);
    map_drop(&mut scene, MAP_COLOURED[2], (5, 3), MouseButton::Right);
    check("map-after-move", &scene.canvas);
    check("map-icon", &Scene::icon("Map", 1.0).canvas);
    // At 150 pixels a tile, lines are four pixels wide, and the halves of
    // divided squares must still fill them.
    check("map-huge", &map_scene("classic", 7.5).canvas);
}

/// Errors on every colour, with the regions' numbers. At 60 pixels a tile, lines
/// are wider than C's, here and in `map_looks`.
#[test]
fn map_errors() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            let mut scene = map_scene(theme, scale);
            for (from, to) in MAP_COLOURED
                .into_iter()
                .zip([(4, 5), (5, 2), (4, 0), (2, 1)])
            {
                map_drop(&mut scene, from, to, MouseButton::Left);
            }
            scene.press(0, 0, Button::new(ButtonKind::Key('l')));
            check(&format!("map-{size}errors-{theme}"), &scene.canvas);
        }
    }
}

/// Marks of every colour, drags of a colour and of marks, and the cursor on a
/// region with and without a colour.
#[test]
fn map_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            let name = |look: &str| format!("map-{size}{look}-{theme}");
            let mut scene = map_scene(theme, scale);
            for (i, from) in MAP_COLOURED.into_iter().enumerate() {
                map_drop(&mut scene, from, (4, 5), MouseButton::Right);
                if i % 2 == 0 {
                    map_drop(&mut scene, from, (4, 0), MouseButton::Right);
                }
            }
            map_drag(&mut scene, MAP_COLOURED[0], (5, 2), MouseButton::Left);
            check(&name("drag"), &scene.canvas);
            map_drop(
                &mut scene,
                MAP_COLOURED[0],
                MAP_COLOURED[0],
                MouseButton::Left,
            );
            map_drag(&mut scene, (4, 5), (5, 2), MouseButton::Left);
            check(&name("drag-marks"), &scene.canvas);
            map_drop(&mut scene, (0, 0), (0, 0), MouseButton::Left);
            scene.press(0, 0, Button::cursor(CursorKey::Right));
            check(&name("cursor-on-colour"), &scene.canvas);
            scene.press(0, 0, Button::cursor(CursorKey::Down));
            check(&name("cursor"), &scene.canvas);
        }
    }
}

#[test]
fn mosaic() {
    let mut scene = Scene::id("Mosaic", "6x6#1");
    check("mosaic-start", &scene.canvas);
    // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
    let at = |x: i32, y: i32| (16 + 32 * x + 10, 16 + 32 * y + 10);
    let mouse = |b, a| Button::mouse(b, a);
    let (x, y) = at(0, 0);
    scene.click(x, y);
    let (x, y) = at(1, 0);
    scene.press(x, y, mouse(MouseButton::Right, MouseAction::Press));
    scene.press(x, y, mouse(MouseButton::Right, MouseAction::Release));
    // A white drag along the third row, and one black down a column.
    for (b, from, to) in [
        (MouseButton::Right, at(0, 2), at(4, 2)),
        (MouseButton::Left, at(5, 1), at(5, 5)),
    ] {
        scene.press(from.0, from.1, mouse(b, MouseAction::Press));
        scene.press(to.0, to.1, mouse(b, MouseAction::Drag));
        scene.press(to.0, to.1, mouse(b, MouseAction::Release));
    }
    // The keyboard cursor, moved to the second row.
    scene.press(0, 0, Button::cursor(CursorKey::Select));
    scene.press(0, 0, Button::cursor(CursorKey::Down));
    check("mosaic-marked", &scene.canvas);
    // Upstream's icon: satisfied clues in grey, one in error.
    check("mosaic-icon", &Scene::icon("Mosaic", 1.0).canvas);
}

/// The start of a puzzle, a turned tile and upstream's icon.
#[test]
fn net() {
    let mut scene = Scene::id("Net", "7x7#1");
    check("net-start", &scene.canvas);
    // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
    scene.click(32, 32);
    check("net-after-move", &scene.canvas);
    check("net-icon", &Scene::icon("Net", 1.0).canvas);
}

/// Powered and unpowered wires and endpoints, barriers and locked tiles with
/// and without errors; the cursor on both kinds of tile; and a tile partway
/// through its turn. At 147 pixels a tile, wires are wider than C's: 19
/// pixels instead of 15.
#[test]
fn net_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale, tilesize) in [("", 1.0, 32), ("large-", 4.0, 147)] {
            let name = |what: &str| format!("net-{size}{what}-{theme}");
            let id = |id: &'static str| {
                move |p: &mut dyn Puzzle| {
                    p.game_id(id).expect("a valid ID");
                    p.new_game();
                }
            };
            let mut scene = Scene::new_in(theme, "Net", id("5x5b0.3#3"), scale);
            assert_eq!(scene.puzzle.tilesize(), tilesize);
            let cursor = |key| Button::cursor(key);
            for key in [CursorKey::Up, CursorKey::Left, CursorKey::Select2] {
                scene.press(0, 0, cursor(key));
            }
            for _ in 0..3 {
                scene.press(0, 0, cursor(CursorKey::Up));
                scene.press(0, 0, cursor(CursorKey::Select2));
            }
            check(&name("cursor-locked"), &scene.canvas);
            scene.press(0, 0, cursor(CursorKey::Right));
            check(&name("cursor"), &scene.canvas);
            scene.puzzle.process_key(0, 0, Button::key('d'));
            scene.puzzle.timer(0.05);
            scene.puzzle.redraw(&mut scene.canvas);
            check(&name("turning"), &scene.canvas);
        }
    }
}

/// Drawing only what changed leaves the picture that drawing everything
/// gives: nothing of a turn, a lock, the cursor or the flash stays behind.
#[test]
fn net_leaves_nothing_behind() {
    // 32, 72, 172 and 292 pixels a tile.
    for (theme, scale) in ["classic", "light", "dark"]
        .into_iter()
        .flat_map(|theme| [1.0, 2.0, 4.5, 7.5].map(|scale| (theme, scale)))
    {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x4wb0.3#3").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Net", setup, scale);
        let shift_right = Button::cursor(CursorKey::Right).with(Modifiers::SHIFT);
        let script = [
            Button::cursor(CursorKey::Right),
            Button::key('a'),
            Button::key('s'),
            Button::cursor(CursorKey::Down),
            Button::key('f'),
            shift_right,
            Button::key('u'),
        ];
        for (i, button) in script.into_iter().cycle().take(28).enumerate() {
            if i == 25 {
                scene.puzzle.solve().expect("a solution");
            }
            scene.puzzle.process_key(0, 0, button);
            for _ in 0..3 {
                scene.puzzle.timer(0.05);
                scene.puzzle.redraw(&mut scene.canvas);
            }
            scene.puzzle.stop_anim();
            scene.puzzle.redraw(&mut scene.canvas);

            let colours = ThemeSet::builtin()
                .resolve(theme, "Net", scene.puzzle.palette())
                .expect("built-in themes cover every game");
            let (w, h) = (scene.canvas.width(), scene.canvas.height());
            let mut fresh = Canvas::new(w, h, &colours).expect("a size");
            scene.puzzle.force_redraw();
            scene.puzzle.redraw(&mut fresh);
            assert!(
                scene.canvas.pixmap() == fresh.pixmap(),
                "{theme}, step {i} at scale {scale}"
            );
        }
    }
}

#[test]
fn netslide() {
    let mut scene = Scene::id("Netslide", "4x4b1#1");
    check("netslide-start", &scene.canvas);
    // At 48 pixels, square (x, y) starts at (48 + 48x, 48 + 48y). The
    // arrow right of the second row.
    scene.click(48 * 5 + 24, 48 * 2 + 24);
    check("netslide-after-move", &scene.canvas);
    check("netslide-icon", &Scene::icon("Netslide", 1.0).canvas);
}

/// The keyboard cursor on an arrow, a row halfway through its slide, and a
/// frame of the flash. The puzzle is one slide from its solution, with
/// powered and unpowered wires and endpoints, and with barriers.
#[test]
fn netslide_slide() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("5x5b0.4m1#3").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Netslide", setup, 1.0);
        scene.press(0, 0, Button::cursor(CursorKey::Right));
        check(&format!("netslide-cursor-{theme}"), &scene.canvas);
        scene
            .puzzle
            .process_key(0, 0, Button::cursor(CursorKey::Select));
        scene.puzzle.timer(0.06);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("netslide-sliding-{theme}"), &scene.canvas);

        // The slide that wins, from the arrow below the second column. Its
        // flash starts after the animation; in this frame, the centre and
        // the outermost tiles are dark.
        let mut scene = Scene::new_in(theme, "Netslide", setup, 1.0);
        let press = Button::mouse(MouseButton::Left, MouseAction::Press);
        scene.puzzle.process_key(48 * 2 + 24, 48 * 6 + 24, press);
        scene.puzzle.stop_anim();
        scene.puzzle.timer(0.24);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("netslide-flash-{theme}"), &scene.canvas);
    }
}

/// Lines get wider with the tile: twice as wide at 96 pixels a tile and
/// three times at 144. Unlike the other Netslide pictures, these don't
/// match C, whose lines are one pixel wide at every size.
#[test]
fn netslide_large() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("5x5b0.4m1#3").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Netslide", setup, 2.0);
        check(&format!("netslide-large-{theme}"), &scene.canvas);
        scene.press(0, 0, Button::cursor(CursorKey::Right));
        scene
            .puzzle
            .process_key(0, 0, Button::cursor(CursorKey::Select));
        scene.puzzle.timer(0.06);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("netslide-large-sliding-{theme}"), &scene.canvas);
    }
    let setup = |p: &mut dyn Puzzle| {
        p.game_id("3x3b1#1").expect("a valid ID");
        p.new_game();
    };
    let scene = Scene::new_in("light", "Netslide", setup, 3.0);
    check("netslide-larger", &scene.canvas);
}

/// Drawing only what changed leaves the picture that drawing everything
/// gives, with lines of every width: nothing of a slide stays behind. Only
/// the grid and its border are compared, as an arrow's smooth edges get a
/// little darker when it is drawn over itself.
#[test]
fn netslide_leaves_nothing_behind() {
    // 48, 96, 144 and 240 pixels a tile.
    for (theme, scale) in ["classic", "light", "dark"]
        .into_iter()
        .flat_map(|theme| [1.0, 2.0, 3.0, 5.0].map(|scale| (theme, scale)))
    {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("5x5wb0.4#3").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Netslide", setup, scale);
        for i in 0..24 {
            scene.press(0, 0, Button::cursor(CursorKey::Right));
            scene
                .puzzle
                .process_key(0, 0, Button::cursor(CursorKey::Select));
            // Frames in the middle of the slide, then its end.
            for _ in 0..3 {
                scene.puzzle.timer(0.04);
                scene.puzzle.redraw(&mut scene.canvas);
            }
            scene.puzzle.stop_anim();
            scene.puzzle.redraw(&mut scene.canvas);

            let (w, h) = (scene.canvas.width(), scene.canvas.height());
            let ts = scene.puzzle.tilesize() as u32;
            let colours = ThemeSet::builtin()
                .resolve(theme, "Netslide", scene.puzzle.palette())
                .expect("built-in themes cover every game");
            let mut fresh = Canvas::new(w, h, &colours).expect("a size");
            scene.puzzle.force_redraw();
            scene.puzzle.redraw(&mut fresh);
            let grid = ts - ts / 8..=ts * 6 + ts / 8;
            for y in grid.clone() {
                for x in grid.clone() {
                    assert_eq!(
                        scene.canvas.pixmap().pixel(x, y),
                        fresh.pixmap().pixel(x, y),
                        "{theme}, slide {i} at scale {scale}: ({x}, {y})"
                    );
                }
            }
        }
    }
}

#[test]
fn palisade() {
    let mut scene = Scene::id("Palisade", "5x5n5#1");
    check("palisade-start", &scene.canvas);
    palisade_marks(&mut scene);
    check("palisade-after-move", &scene.canvas);
    check("palisade-icon", &Scene::icon("Palisade", 1.0).canvas);
}

/// Clicks the edge between two squares.
fn palisade_click(scene: &mut Scene, (x, y): (i32, i32), side: (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let at = |square: i32, step: i32| ts / 2 + ts * square + ts / 2 + step * (ts / 2 - 2);
    let press = Button::mouse(button, MouseAction::Press);
    scene.press(at(x, side.0), at(y, side.1), press);
}

/// Walls from the solution around the first squares and marks on the other
/// edges there; then some mistakes.
fn palisade_marks(scene: &mut Scene) {
    for (square, side, is_wall) in palisade_solution(scene) {
        if square.1 < 3 {
            let button = [MouseButton::Right, MouseButton::Left][usize::from(is_wall)];
            palisade_click(scene, square, side, button);
        }
    }
    // Too many walls for the 2, a wall inside a region, and one around a
    // single square.
    for (square, side) in [
        ((0, 4), (1, 0)),
        ((1, 4), (1, 0)),
        ((4, 4), (-1, 0)),
        ((4, 4), (0, -1)),
    ] {
        palisade_click(scene, square, side, MouseButton::Left);
    }
}

/// An edge, as a square and the step to the next one, and whether the solution
/// has a wall there.
type PalisadeEdge = ((i32, i32), (i32, i32), bool);

/// Every edge between two squares.
fn palisade_solution(scene: &Scene) -> Vec<PalisadeEdge> {
    use puzzles_core::game::{Game, GameCtx};
    use puzzles_games::palisade::{Move, Palisade};

    let id = scene.puzzle.get_game_id().expect("a game");
    let (params, desc) = id.split_once(':').expect("a descriptive ID");
    let mut p = Palisade::default_params();
    Palisade::decode_params(&mut p, params);
    let state = Palisade::new_game(&mut GameCtx::new(), &p, desc);
    let Ok(Move::Solve(walls)) = Palisade::solve(&state, &state, None) else {
        panic!("{id} has a solution");
    };
    let mut edges = Vec::new();
    for ((x, y), around) in (0..p.h)
        .flat_map(|y| (0..p.w).map(move |x| (x, y)))
        .zip(walls)
    {
        if x + 1 < p.w {
            edges.push(((x, y), (1, 0), around & 2 != 0));
        }
        if y + 1 < p.h {
            edges.push(((x, y), (0, 1), around & 4 != 0));
        }
    }
    edges
}

/// Walls, marks and errors; the cursor on a wall, on an edge without one, in
/// the corner of four squares and in a square, and in one while it moves by
/// whole squares; and the flash. At 143 pixels a tile, the cursor's lines are
/// wider than C's.
#[test]
fn palisade_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale, tilesize) in [("", 1.0, 48), ("large-", 3.0, 143)] {
            let name = |look: &str| format!("palisade-{size}{look}-{theme}");
            let scene = |prefs: &str| {
                let setup = |p: &mut dyn Puzzle| {
                    p.load_prefs(&mut prefs.as_bytes()).expect("valid");
                    p.game_id("5x5n5#1").expect("a valid ID");
                    p.new_game();
                };
                let mut scene = Scene::new_in(theme, "Palisade", setup, scale);
                assert_eq!(scene.puzzle.tilesize(), tilesize);
                palisade_marks(&mut scene);
                // From the last click to the first square.
                for key in [CursorKey::Left, CursorKey::Up].repeat(10) {
                    scene.press(0, 0, Button::cursor(key));
                }
                scene
            };
            let mut half = scene("");
            check(&name("cursor-square"), &half.canvas);
            for (key, on) in [
                (CursorKey::Right, "edge"),
                (CursorKey::Down, "corner"),
                (CursorKey::Left, "edge-below"),
            ] {
                half.press(0, 0, Button::cursor(key));
                check(&name(&format!("cursor-{on}")), &half.canvas);
            }
            let full = scene("cursor-mode=full\nclear-complete-regions=true\n");
            check(&name("cursor-full"), &full.canvas);
        }

        let setup = |p: &mut dyn Puzzle| {
            p.game_id("5x5n5#1").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Palisade", setup, 1.0);
        for (square, side, is_wall) in palisade_solution(&scene) {
            if is_wall {
                palisade_click(&mut scene, square, side, MouseButton::Left);
            }
        }
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // Undone and done again, it flashes: the second of its five frames.
        scene.press(0, 0, Button::new(ButtonKind::Ui(UiAction::Undo)));
        scene
            .puzzle
            .process_key(0, 0, Button::new(ButtonKind::Ui(UiAction::Redo)));
        scene.puzzle.timer(0.2);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("palisade-flash-{theme}"), &scene.canvas);
    }
}

/// Runs of up to two digits, and two given squares.
const PATTERN: &str = "7x6:1/2.1/6/1/1.2/4/2/3/1.2/6/1.1/3/1.2,Dzam";

/// Squares of every kind, with a row that can't be right.
fn pattern_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(PATTERN).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Pattern", setup, scale);
    for (from, to, button) in [
        ((1, 2), (6, 2), MouseButton::Left),
        ((0, 0), (2, 0), MouseButton::Right),
        ((0, 3), (0, 5), MouseButton::Right),
        ((1, 3), (4, 3), MouseButton::Right),
        ((5, 3), (5, 4), MouseButton::Left),
        ((6, 3), (6, 3), MouseButton::Right),
    ] {
        for (at, action) in [
            (from, MouseAction::Press),
            (to, MouseAction::Drag),
            (to, MouseAction::Release),
        ] {
            let (x, y) = pattern_square(&scene, at);
            scene.press(x, y, Button::mouse(button, action));
        }
    }
    scene
}

/// The middle of a square of a 5 to 9 × 5 to 9 puzzle.
fn pattern_square(scene: &Scene, (x, y): (i32, i32)) -> (i32, i32) {
    let ts = scene.puzzle.tilesize();
    let middle = |x: i32| 3 * ts / 4 + ts / 2 + ts * (3 + x) + ts / 2;
    (middle(x), middle(y))
}

#[test]
fn pattern() {
    let mut scene = Scene::id("Pattern", "10x10#1");
    check("pattern-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("pattern-solved", &scene.canvas);
    check("pattern-icon", &Scene::icon("Pattern", 1.0).canvas);
}

/// The cursor on squares of every kind, and dragging.
#[test]
fn pattern_looks() {
    use CursorKey::{Down, Right};
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 4.0)] {
            let name = |look: &str| format!("pattern-{size}{look}-{theme}");
            let mut scene = pattern_played(theme, scale);
            check(&name("looks"), &scene.canvas);
            // From the top left corner.
            let mut cursor = |keys: &[CursorKey], on: &str| {
                for &key in keys {
                    scene.press(0, 0, Button::cursor(key));
                }
                check(&name(&format!("cursor-{on}")), &scene.canvas);
            };
            cursor(&[Right], "white");
            cursor(&[Down], "unknown");
            cursor(&[Down], "black");
        }

        let mut scene = pattern_played(theme, 1.0);
        for (at, action) in [((2, 1), MouseAction::Press), ((4, 4), MouseAction::Drag)] {
            let (x, y) = pattern_square(&scene, at);
            scene.press(x, y, Button::mouse(MouseButton::Middle, action));
        }
        check(&format!("pattern-drag-{theme}"), &scene.canvas);
    }
}

/// A frame of the flash, with the colours the other way round.
#[test]
fn pattern_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("5x5:1/2/5/2/1/1/3/5/1/1").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Pattern", setup, 1.0);
        for (from, to, button) in [
            ((0, 0), (4, 0), MouseButton::Right),
            ((0, 1), (4, 1), MouseButton::Right),
            ((0, 3), (4, 3), MouseButton::Right),
            ((0, 4), (4, 4), MouseButton::Right),
            ((0, 2), (4, 2), MouseButton::Left),
            ((1, 1), (3, 1), MouseButton::Left),
            ((2, 3), (2, 4), MouseButton::Left),
            ((2, 0), (2, 0), MouseButton::Left),
        ] {
            for (at, action) in [
                (from, MouseAction::Press),
                (to, MouseAction::Drag),
                (to, MouseAction::Release),
            ] {
                let (x, y) = pattern_square(&scene, at);
                let button = Button::mouse(button, action);
                scene.puzzle.process_key(x, y, button);
            }
        }
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // For the first and last third of 0.13 seconds.
        scene.puzzle.timer(0.02);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("pattern-flash-{theme}"), &scene.canvas);
    }
}

/// A puzzle with several clues of both kinds, next to each other too.
const PEARL: &str = "7x6dt:cWbBWfWBbWfWkBBbB";

fn pearl_scene(theme: &str, style: &str, id: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        let prefs = format!("appearance={style}\n");
        p.load_prefs(&mut prefs.as_bytes()).expect("valid");
        p.game_id(id).expect("a valid ID");
        p.new_game();
    };
    Scene::new_in(theme, "Pearl", setup, scale)
}

fn pearl_mouse(scene: &mut Scene, style: &str, at: (f64, f64), button: Button) {
    let tilesize = (scene.puzzle.tilesize() - 1) / 2 * 2 + 1;
    let border = tilesize / if style == "loopy" { 8 } else { 2 };
    let pixel = |v: f64| border + (f64::from(tilesize) * (v + 0.5)) as i32;
    scene.press(pixel(at.0), pixel(at.1), button);
}

/// Drags with the left button from square to square.
fn pearl_draw(scene: &mut Scene, style: &str, squares: &[(i32, i32)]) {
    let mouse = |action| Button::mouse(MouseButton::Left, action);
    let at = |i: usize| (f64::from(squares[i].0), f64::from(squares[i].1));
    pearl_mouse(scene, style, at(0), mouse(MouseAction::Press));
    for i in 1..squares.len() {
        pearl_mouse(scene, style, at(i), mouse(MouseAction::Drag));
    }
    pearl_mouse(
        scene,
        style,
        at(squares.len() - 1),
        mouse(MouseAction::Release),
    );
}

/// Lines, some in a loop that is too short, right and wrong clues, crosses, and a drag with
/// the keyboard that takes lines away and then draws.
fn pearl_played(theme: &str, style: &str, scale: f64) -> Scene {
    let mut scene = pearl_scene(theme, style, PEARL, scale);
    pearl_draw(
        &mut scene,
        style,
        &[
            (0, 4),
            (0, 0),
            (1, 0),
            (1, 2),
            (3, 2),
            (3, 1),
            (2, 1),
            (2, 0),
            (5, 0),
        ],
    );
    pearl_draw(&mut scene, style, &[(4, 4), (5, 4), (5, 5), (4, 5), (4, 4)]);
    for (x, y) in [
        (5.4, 2.0),
        (6.0, 2.4),
        (4.4, 2.0),
        (1.4, 0.0),
        (2.0, 4.4),
        (2.4, 5.0),
    ] {
        for action in [MouseAction::Press, MouseAction::Release] {
            pearl_mouse(
                &mut scene,
                style,
                (x, y),
                Button::mouse(MouseButton::Right, action),
            );
        }
    }
    for key in [
        &[CursorKey::Right; 4][..],
        &[CursorKey::Select],
        &[CursorKey::Right; 3],
        &[CursorKey::Down],
    ]
    .concat()
    {
        scene.press(0, 0, Button::cursor(key));
    }
    scene
}

#[test]
fn pearl() {
    let mut scene = Scene::id("Pearl", "8x8dt#1");
    check("pearl-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("pearl-solved", &scene.canvas);
    check("pearl-icon", &Scene::icon("Pearl", 1.0).canvas);
}

#[test]
fn pearl_looks() {
    for theme in ["classic", "light", "dark"] {
        for style in ["traditional", "loopy"] {
            for (size, scale) in [("", 1.0), ("large-", 2.0)] {
                let mut scene = pearl_played(theme, style, scale);
                check(&format!("pearl-{size}{style}-{theme}"), &scene.canvas);
                // The cursor on clues, on a line and beside crosses.
                scene.press(0, 0, Button::key('\x1b'));
                for (name, keys) in [
                    ("white", [CursorKey::Left; 3]),
                    ("black", [CursorKey::Down, CursorKey::Left, CursorKey::Left]),
                ] {
                    for key in keys {
                        scene.press(0, 0, Button::cursor(key));
                    }
                    if size.is_empty() && style == "traditional" {
                        check(&format!("pearl-cursor-{name}-{theme}"), &scene.canvas);
                    }
                }
            }
        }
    }
}

/// A frame of the flash.
#[test]
fn pearl_flash() {
    for theme in ["classic", "light", "dark"] {
        for style in ["traditional", "loopy"] {
            let mut scene = pearl_scene(theme, style, PEARL, 1.0);
            pearl_draw(
                &mut scene,
                style,
                &[
                    (0, 0),
                    (1, 0),
                    (1, 2),
                    (3, 2),
                    (3, 1),
                    (2, 1),
                    (2, 0),
                    (6, 0),
                    (6, 2),
                    (5, 2),
                    (5, 1),
                    (4, 1),
                    (4, 4),
                    (5, 4),
                    (5, 3),
                    (6, 3),
                    (6, 5),
                    (3, 5),
                    (3, 3),
                    (2, 3),
                    (2, 5),
                    (0, 5),
                    (0, 4),
                    (1, 4),
                    (1, 3),
                    (0, 3),
                    (0, 0),
                ],
            );
            assert_eq!(scene.puzzle.status(), GameStatus::Won);
            // In the first third of half a second.
            scene.puzzle.timer(0.05);
            scene.puzzle.redraw(&mut scene.canvas);
            check(&format!("pearl-flash-{style}-{theme}"), &scene.canvas);
        }
    }
}

#[test]
fn pegs() {
    let mut scene = Scene::id("Pegs", "7x7cross#1");
    check("pegs-start", &scene.canvas);
    // At 33 pixels, square (x, y) starts at (16 + 33x, 16 + 33y).
    let at = |x: i32, y: i32| (32 + 33 * x, 32 + 33 * y);
    let left = |action| Button::mouse(MouseButton::Left, action);
    // Dragged off the board's edge, where it covers the bevel.
    let ((x, y), (px, py)) = (at(3, 1), at(5, 1));
    scene.press(x, y, left(MouseAction::Press));
    scene.press(px, py, left(MouseAction::Drag));
    check("pegs-dragging", &scene.canvas);
    let (x, y) = at(3, 3);
    scene.press(x, y, left(MouseAction::Release));
    check("pegs-after-move", &scene.canvas);
    check("pegs-icon", &Scene::icon("Pegs", 1.0).canvas);
}

/// The cursor on a hole, on a peg and on a peg chosen to jump.
#[test]
fn pegs_cursor() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x2:HPPHOPHO").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Pegs", setup, 1.0);
        let key = |k| Button::cursor(k);
        scene.press(0, 0, key(CursorKey::Select));
        check(&format!("pegs-cursor-hole-{theme}"), &scene.canvas);
        scene.press(0, 0, key(CursorKey::Right));
        check(&format!("pegs-cursor-peg-{theme}"), &scene.canvas);
        scene.press(0, 0, key(CursorKey::Select));
        check(&format!("pegs-chosen-{theme}"), &scene.canvas);
    }
}

/// The start of a puzzle, some squares coloured and upstream's icon.
#[test]
fn range() {
    let mut scene = Scene::id("Range", "9x6#1");
    check("range-start", &scene.canvas);
    // Hints, which are black squares and dots.
    for _ in 0..12 {
        scene.press(0, 0, Button::key('h'));
    }
    check("range-after-move", &scene.canvas);
    check("range-icon", &Scene::icon("Range", 1.0).canvas);
}

/// Black squares that touch, numbers that see too much and too little, a
/// part cut off, and the cursor on every kind of square. At 128 pixels a
/// tile, lines are wider than C's.
#[test]
fn range_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale, tilesize) in [("", 1.0, 32), ("large-", 4.0, 128)] {
            let setup = |p: &mut dyn Puzzle| {
                p.game_id("6x4:a7g2g5f").expect("a valid ID");
                p.new_game();
            };
            let mut scene = Scene::new_in(theme, "Range", setup, scale);
            assert_eq!(scene.puzzle.tilesize(), tilesize);
            for (y, row) in ["  .#  ", ".## .#", "# ..  ", "     #"].iter().enumerate() {
                for (x, c) in row.chars().enumerate() {
                    let at = |n: usize| tilesize * n as i32 + tilesize;
                    let button = match c {
                        '#' => MouseButton::Left,
                        '.' => MouseButton::Right,
                        _ => continue,
                    };
                    scene.press(at(x), at(y), Button::mouse(button, MouseAction::Press));
                }
            }
            check(&format!("range-{size}marks-{theme}"), &scene.canvas);
            // The last click left the cursor in the bottom right corner.
            for (key, on) in [
                (CursorKey::Up, "black"),
                (CursorKey::Up, "number"),
                (CursorKey::Left, "empty"),
                (CursorKey::Up, "dot"),
                (CursorKey::Left, "wrong-number"),
                (CursorKey::Left, "wrong-black"),
            ] {
                scene.press(0, 0, Button::cursor(key));
                check(&format!("range-{size}cursor-{on}-{theme}"), &scene.canvas);
            }
        }
    }
}

/// A plain and a dark frame of the flash.
#[test]
fn range_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("5x4#1").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Range", setup, 1.0);
        // Hints up to the one that wins.
        while scene.puzzle.status() == GameStatus::Ongoing {
            scene.puzzle.stop_anim();
            scene.puzzle.process_key(0, 0, Button::key('h'));
        }
        for frame in ["won", "flash"] {
            scene.puzzle.redraw(&mut scene.canvas);
            check(&format!("range-{frame}-{theme}"), &scene.canvas);
            scene.puzzle.timer(0.2);
        }
    }
}

/// Drawing only what changed leaves the picture that drawing everything
/// gives: nothing of an error, the cursor or the flash stays behind.
#[test]
fn range_leaves_nothing_behind() {
    // 32, 64, 144 and 240 pixels a tile.
    for (theme, scale) in ["classic", "light", "dark"]
        .into_iter()
        .flat_map(|theme| [1.0, 2.0, 4.5, 7.5].map(|scale| (theme, scale)))
    {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x3#3").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Range", setup, scale);
        let script = [
            Button::cursor(CursorKey::Right),
            Button::cursor(CursorKey::Select),
            Button::cursor(CursorKey::Down),
            Button::cursor(CursorKey::Select),
            Button::cursor(CursorKey::Right),
            Button::cursor(CursorKey::Select),
            Button::cursor(CursorKey::Select2),
            Button::cursor(CursorKey::Down).with(Modifiers::SHIFT),
            Button::cursor(CursorKey::Left).with(Modifiers::SHIFT),
            Button::cursor(CursorKey::Select),
            Button::key('u'),
            Button::cursor(CursorKey::Up),
            Button::cursor(CursorKey::Up),
            Button::cursor(CursorKey::Left),
        ];
        for (i, button) in script.into_iter().cycle().take(40).enumerate() {
            if i == 38 {
                scene.puzzle.solve().expect("a solution");
            }
            scene.press(0, 0, button);

            let colours = ThemeSet::builtin()
                .resolve(theme, "Range", scene.puzzle.palette())
                .expect("built-in themes cover every game");
            let (w, h) = (scene.canvas.width(), scene.canvas.height());
            let mut fresh = Canvas::new(w, h, &colours).expect("a size");
            scene.puzzle.force_redraw();
            scene.puzzle.redraw(&mut fresh);
            // At 32 pixels, the lines are C's polygons, whose anti-aliased
            // corners get stronger when drawn again. Leave those out.
            let near_line = |v: usize| scale < 1.5 && (v + 17) % 32 <= 2;
            let is_corner = |i: usize| near_line(i % w as usize) && near_line(i / w as usize);
            let same = scene
                .canvas
                .pixmap()
                .pixels()
                .iter()
                .zip(fresh.pixmap().pixels())
                .enumerate()
                .all(|(i, (a, b))| a == b || is_corner(i));
            assert!(same, "{theme}, step {i} at scale {scale}");
        }
    }
}

/// Sends a mouse button at a point given in halves of a square.
fn rect_mouse(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton, action: MouseAction) {
    let ts = scene.puzzle.tilesize();
    let pixel = |x: i32| ts * 3 / 4 + x * ts / 2;
    scene.press(pixel(x), pixel(y), Button::mouse(button, action));
}

/// Presses at one corner of a rectangle and moves to the other, but doesn't let
/// go yet. Corners are given in squares.
fn rect_drag(scene: &mut Scene, from: (i32, i32), to: (i32, i32), button: MouseButton) {
    let double = |(x, y)| (2 * x, 2 * y);
    rect_mouse(scene, double(from), button, MouseAction::Press);
    rect_mouse(scene, double(to), button, MouseAction::Drag);
}

/// Four finished rectangles, one without a number, and single lines.
fn rect_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id("6x5:a6h4d3a3_4c4b2a4b").expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Rectangles", setup, scale);
    for (from, to) in [
        ((0, 0), (3, 2)),
        ((5, 0), (6, 3)),
        ((0, 4), (2, 5)),
        ((0, 2), (2, 4)),
        ((3, 0), (4, 2)),
    ] {
        rect_drag(&mut scene, from, to, MouseButton::Left);
        let to = (2 * to.0, 2 * to.1);
        rect_mouse(&mut scene, to, MouseButton::Left, MouseAction::Release);
    }
    for edge in [(8, 7), (8, 9)] {
        rect_mouse(&mut scene, edge, MouseButton::Left, MouseAction::Press);
        rect_mouse(&mut scene, edge, MouseButton::Left, MouseAction::Release);
    }
    scene
}

#[test]
fn rect() {
    let mut scene = Scene::id("Rectangles", "7x7#1");
    check("rectangles-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("rectangles-solved", &scene.canvas);
    check("rectangles-icon", &Scene::icon("Rectangles", 1.0).canvas);
}

/// Lines and finished rectangles, a rectangle being drawn and one being cleared,
/// and the cursor on an unfinished and on a finished rectangle.
#[test]
fn rect_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 4.0)] {
            let name = |look: &str| format!("rectangles-{size}{look}-{theme}");
            // Letting go here cancels.
            let outside = (-2, -2);
            let mut scene = rect_played(theme, scale);
            check(&name("looks"), &scene.canvas);
            rect_drag(&mut scene, (2, 2), (5, 3), MouseButton::Left);
            check(&name("drag"), &scene.canvas);
            rect_mouse(&mut scene, outside, MouseButton::Left, MouseAction::Release);
            rect_drag(&mut scene, (1, 1), (4, 4), MouseButton::Right);
            check(&name("clear"), &scene.canvas);
            rect_mouse(
                &mut scene,
                outside,
                MouseButton::Right,
                MouseAction::Release,
            );
            // From the top left corner.
            scene.press(0, 0, Button::cursor(CursorKey::Right));
            check(&name("cursor-finished"), &scene.canvas);
            for key in [
                CursorKey::Right,
                CursorKey::Right,
                CursorKey::Down,
                CursorKey::Down,
            ] {
                scene.press(0, 0, Button::cursor(key));
            }
            check(&name("cursor"), &scene.canvas);
        }
    }
}

#[test]
fn samegame() {
    let mut scene = Scene::id("Same Game", "7x5c4s2#1");
    check("samegame-start", &scene.canvas);
    // Two clicks remove a group: here the two squares from (2, 0).
    scene
        .click(16 + 32 * 2 + 16, 32)
        .click(16 + 32 * 2 + 16, 32);
    check("samegame-after-move", &scene.canvas);
    check("samegame-icon", &Scene::icon("Same Game", 1.0).canvas);
}

/// All nine colours with the cursor on a square, on a selected one and on
/// an empty one, then the flash and the squares left when no group is.
#[test]
fn samegame_marks() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("6x4c9:0,0,0,0,0,0,1,2,3,4,5,0,6,7,8,9,9,1,1,2,3,7,8,6")
                .expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Same Game", setup, 1.0);
        let key = Button::cursor;
        scene.press(0, 0, key(CursorKey::Down));
        check(&format!("samegame-cursor-{theme}"), &scene.canvas);
        // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
        scene.press(0, 0, key(CursorKey::Up));
        check(&format!("samegame-cursor-empty-{theme}"), &scene.canvas);
        for k in [CursorKey::Down, CursorKey::Down] {
            scene.press(0, 0, key(k));
        }
        for _ in 0..3 {
            scene.press(0, 0, key(CursorKey::Right));
        }
        scene.press(0, 0, key(CursorKey::Select));
        check(&format!("samegame-selected-{theme}"), &scene.canvas);
        scene.puzzle.process_key(0, 0, key(CursorKey::Select));
        for frame in ["flash-1", "flash-2", "stuck"] {
            scene.puzzle.timer(0.1);
            scene.puzzle.redraw(&mut scene.canvas);
            check(&format!("samegame-{frame}-{theme}"), &scene.canvas);
        }
    }
}

/// The start of a puzzle, its first links and upstream's icon.
#[test]
fn signpost() {
    let mut scene = Scene::id("Signpost", "4x4c#1");
    check("signpost-start", &scene.canvas);
    for link in signpost_path("4x4c", "4x4c#1").windows(2).take(3) {
        signpost_drag(&mut scene, link[0], link[1], MouseButton::Left);
        signpost_drop(&mut scene, link[1], MouseButton::Left);
    }
    check("signpost-after-move", &scene.canvas);
    check("signpost-icon", &Scene::icon("Signpost", 1.0).canvas);
}

/// The squares of a puzzle in the order of its path.
fn signpost_path(params: &str, id: &str) -> Vec<(i32, i32)> {
    use puzzles_core::game::{Game, GameCtx};
    use puzzles_games::signpost::{Move, Signpost};

    let desc = {
        let puzzle = Scene::id("Signpost", id).puzzle;
        let id = puzzle.get_game_id().expect("a game");
        id.split_once(':').expect("a descriptive ID").1.to_owned()
    };
    let mut p = Signpost::default_params();
    Signpost::decode_params(&mut p, params);
    let state = Signpost::new_game(&mut GameCtx::new(), &p, &desc);
    let Ok(Move::Solve(squares)) = Signpost::solve(&state, &state, None) else {
        panic!("{id} has a solution");
    };
    let mut path: Vec<_> = (0..).zip(squares).collect();
    path.sort_by_key(|(_, (number, _))| *number);
    path.into_iter().map(|(i, _)| (i % p.w, i / p.w)).collect()
}

/// The pixel in the middle of a square.
fn signpost_pixel(scene: &Scene, (x, y): (i32, i32)) -> (i32, i32) {
    let tilesize = scene.puzzle.tilesize();
    (tilesize * x + tilesize, tilesize * y + tilesize)
}

/// Starts a drag, and leaves it over another square.
fn signpost_drag(scene: &mut Scene, from: (i32, i32), to: (i32, i32), button: MouseButton) {
    for (at, action) in [(from, MouseAction::Press), (to, MouseAction::Drag)] {
        let (x, y) = signpost_pixel(scene, at);
        scene.press(x, y, Button::mouse(button, action));
    }
}

fn signpost_drop(scene: &mut Scene, at: (i32, i32), button: MouseButton) {
    let (x, y) = signpost_pixel(scene, at);
    scene.press(x, y, Button::mouse(button, MouseAction::Release));
}

/// A puzzle with chains of several colours, and given and found numbers,
/// linked on one side, on both or not at all.
fn signpost_marks_scene(theme: &str, scale: f64) -> Scene {
    let id = "7x7c#3";
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(id).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Signpost", setup, scale);
    for (i, link) in signpost_path("7x7c", id).windows(2).enumerate() {
        if i % 3 != 2 {
            signpost_drag(&mut scene, link[0], link[1], MouseButton::Left);
            signpost_drop(&mut scene, link[1], MouseButton::Left);
        }
    }
    scene
}

/// Two squares with the number 3, of which one is given: the other's number
/// is red.
#[test]
fn signpost_errors() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x2:1ccc3eagg8a").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Signpost", setup, 1.0);
        for x in 0..2 {
            signpost_drag(&mut scene, (x, 0), (x + 1, 0), MouseButton::Left);
            signpost_drop(&mut scene, (x + 1, 0), MouseButton::Left);
        }
        check(&format!("signpost-errors-{theme}"), &scene.canvas);
    }
}

/// Chains and numbers, drags forwards and backwards, and the cursor on a
/// number, on a chain and dragging. At 144 pixels a tile, lines are wider than
/// C's.
#[test]
fn signpost_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale, tilesize) in [("", 1.0, 48), ("large-", 3.0, 144)] {
            let name = |look: &str| format!("signpost-{size}{look}-{theme}");
            let mut scene = signpost_marks_scene(theme, scale);
            assert_eq!(scene.puzzle.tilesize(), tilesize);
            check(&name("marks"), &scene.canvas);

            // From `b+2` to 16, which numbers its chain while the drag is over
            // it; and back from 49 to `d+2`, which doesn't point to it.
            signpost_drag(&mut scene, (4, 0), (3, 0), MouseButton::Left);
            check(&name("drag"), &scene.canvas);
            signpost_drop(&mut scene, (4, 0), MouseButton::Left);
            signpost_drag(&mut scene, (6, 6), (5, 5), MouseButton::Right);
            check(&name("drag-back"), &scene.canvas);
            signpost_drop(&mut scene, (6, 6), MouseButton::Right);

            for (keys, on) in [
                (&[CursorKey::Down][..], "number"),
                (&[CursorKey::Down], "chain"),
                (&[CursorKey::Select, CursorKey::Right], "drag"),
            ] {
                for &key in keys {
                    scene.press(0, 0, Button::cursor(key));
                }
                check(&name(&format!("cursor-{on}")), &scene.canvas);
            }
        }
    }
}

/// Every kind of mark, right and wrong: black squares that touch and one that doesn't,
/// circled numbers that are equal, and a corner that is cut off.
fn singles_marked(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id("6x5:123456234561341212452134561245")
            .expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Singles", setup, scale);
    for (y, row) in ["o   # ", " #   #", " ##   ", "    o ", "o  #  "]
        .iter()
        .enumerate()
    {
        for (x, c) in row.chars().enumerate() {
            let button = match c {
                '#' => MouseButton::Left,
                'o' => MouseButton::Right,
                _ => continue,
            };
            singles_click(&mut scene, (x as i32, y as i32), button);
        }
    }
    // Two circled 2s in a row.
    singles_click(&mut scene, (3, 2), MouseButton::Right);
    singles_click(&mut scene, (5, 2), MouseButton::Right);
    scene
}

/// Clicks on a square, or outside the grid.
fn singles_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let middle = |v: i32| ts / 2 + ts * v + ts / 2;
    let button = Button::mouse(button, MouseAction::Press);
    scene.press(middle(x), middle(y), button);
}

#[test]
fn singles() {
    let mut scene = Scene::id("Singles", "8x8dk#1");
    check("singles-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("singles-solved", &scene.canvas);
    check("singles-icon", &Scene::icon("Singles", 1.0).canvas);
    // Two digits.
    check("singles-wide", &Scene::id("Singles", "12x4de#1").canvas);
}

/// All marks, without and with the numbers on black squares, and the cursor on every
/// kind of square.
#[test]
fn singles_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            let mut scene = singles_marked(theme, scale);
            check(&format!("singles-{size}marks-{theme}"), &scene.canvas);
            let outside = (-1, 0);
            singles_click(&mut scene, outside, MouseButton::Left);
            check(&format!("singles-{size}numbers-{theme}"), &scene.canvas);
            for (key, on) in [
                (CursorKey::Down, "white"),
                (CursorKey::Right, "wrong-black"),
                (CursorKey::Up, "white-2"),
                (CursorKey::Left, "circle"),
                (CursorKey::Left, "wrong-white"),
                (CursorKey::Left, "black"),
            ] {
                scene.press(0, 0, Button::cursor(key));
                if on != "white-2" {
                    check(&format!("singles-{size}cursor-{on}-{theme}"), &scene.canvas);
                }
            }
        }
    }
}

/// A frame of the flash.
#[test]
fn singles_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("3x2:113231").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Singles", setup, 1.0);
        singles_click(&mut scene, (2, 0), MouseButton::Right);
        let first = scene.puzzle.tilesize();
        let click = Button::mouse(MouseButton::Left, MouseAction::Press);
        scene.puzzle.process_key(first, first, click);
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // The second of five parts of 0.7 seconds.
        scene.puzzle.timer(0.2);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("singles-flash-{theme}"), &scene.canvas);
    }
}

#[test]
fn sixteen() {
    let mut scene = Scene::id("Sixteen", "4x4#1");
    check("sixteen-start", &scene.canvas);
    // At 48 pixels, square (x, y) starts at (48 + 48x, 48 + 48y). The
    // arrow right of the second row.
    scene.click(48 * 5 + 24, 48 * 2 + 24);
    check("sixteen-after-move", &scene.canvas);
    check("sixteen-icon", &Scene::icon("Sixteen", 1.0).canvas);
}

/// The keyboard cursor on a tile and on an arrow, which Light and Dark
/// colour apart from the bevels.
#[test]
fn sixteen_cursor() {
    for theme in ["classic", "light", "dark"] {
        let mut scene = Scene::icon_in(theme, "Sixteen", 1.0);
        scene.press(0, 0, Button::cursor(CursorKey::Down));
        scene.press(0, 0, Button::cursor(CursorKey::Down));
        check(&format!("sixteen-cursor-tile-{theme}"), &scene.canvas);
        scene.press(0, 0, Button::cursor(CursorKey::Left));
        check(&format!("sixteen-cursor-arrow-{theme}"), &scene.canvas);
    }
}

/// The start of a puzzle, some lines and upstream's icon.
#[test]
fn slant() {
    let mut scene = Scene::id("Slant", "8x8#1");
    check("slant-start", &scene.canvas);
    // At 32 pixels, square (x, y) starts at (32 + 32x, 32 + 32y).
    scene.click(48, 48).click(80, 48).click(80, 48);
    check("slant-after-move", &scene.canvas);
    check("slant-icon", &Scene::icon("Slant", 1.0).canvas);
}

/// Loops, wrong numbers and lines connected to the border, which fade if
/// the player likes; and the cursor on an empty square, a line and a line in
/// a loop. At 128 pixels a tile, lines are wider than C's.
#[test]
fn slant_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale, tilesize) in [("", 1.0, 32), ("large-", 4.0, 128)] {
            let name = |what: &str| format!("slant-{size}{what}-{theme}");
            let setup = |prefs: &'static str| {
                move |p: &mut dyn Puzzle| {
                    p.load_prefs(&mut prefs.as_bytes()).expect("valid");
                    p.game_id("5x4#1").expect("a valid ID");
                    p.new_game();
                }
            };
            for (prefs, lines) in [("", "lines"), ("fade-grounded=true\n", "faded")] {
                let mut scene = Scene::new_in(theme, "Slant", setup(prefs), scale);
                assert_eq!(scene.puzzle.tilesize(), tilesize);
                // Along the first row, then down and back.
                let rows = ["/\\/\\/", "\\/ /\\", " \\/  ", "/ \\/\\"];
                for (y, row) in rows.into_iter().enumerate() {
                    for (x, c) in row.chars().enumerate() {
                        let (x, y) = (x as i32, y as i32);
                        let at = |n| tilesize + tilesize * n + tilesize / 2;
                        let button = match c {
                            '\\' => MouseButton::Left,
                            '/' => MouseButton::Right,
                            _ => continue,
                        };
                        scene.press(at(x), at(y), Button::mouse(button, MouseAction::Press));
                    }
                }
                check(&name(lines), &scene.canvas);
                if lines == "faded" {
                    continue;
                }
                scene.press(0, 0, Button::cursor(CursorKey::Select));
                check(&name("cursor-loop"), &scene.canvas);
                for _ in 0..2 {
                    scene.press(0, 0, Button::cursor(CursorKey::Right));
                }
                check(&name("cursor-line"), &scene.canvas);
                scene.press(0, 0, Button::cursor(CursorKey::Down));
                check(&name("cursor-empty"), &scene.canvas);
            }
        }
    }
}

/// The first frame of the flash, and the solved puzzle.
#[test]
fn slant_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("2x2:c13b1a").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Slant", setup, 1.0);
        let press = |button| Button::mouse(button, MouseAction::Press);
        scene.press(48, 48, press(MouseButton::Left));
        scene.press(80, 48, press(MouseButton::Right));
        scene.press(48, 80, press(MouseButton::Left));
        scene.puzzle.process_key(80, 80, press(MouseButton::Left));
        for frame in ["flash", "won"] {
            scene.puzzle.timer(0.05);
            scene.puzzle.redraw(&mut scene.canvas);
            check(&format!("slant-{frame}-{theme}"), &scene.canvas);
            scene.puzzle.stop_anim();
        }
    }
}

/// Drawing only what changed leaves the picture that drawing everything
/// gives: nothing of a line, the cursor or the flash stays behind.
#[test]
fn slant_leaves_nothing_behind() {
    // 32, 64, 144 and 240 pixels a tile.
    for (theme, scale) in ["classic", "light", "dark"]
        .into_iter()
        .flat_map(|theme| [1.0, 2.0, 4.5, 7.5].map(|scale| (theme, scale)))
    {
        let setup = |p: &mut dyn Puzzle| {
            p.load_prefs(&mut &b"fade-grounded=true\n"[..])
                .expect("valid");
            p.game_id("3x3#3").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Slant", setup, scale);
        let script = [
            Button::key('/'),
            Button::cursor(CursorKey::Right),
            Button::key('\\'),
            Button::cursor(CursorKey::Down),
            Button::key('/'),
            Button::cursor(CursorKey::Left),
            Button::key('\\'),
            Button::cursor(CursorKey::Select),
            Button::cursor(CursorKey::Down),
            Button::cursor(CursorKey::Select2),
            Button::cursor(CursorKey::Right),
            Button::cursor(CursorKey::Up),
            Button::key('\u{8}'),
            Button::key('u'),
            Button::cursor(CursorKey::Up),
            Button::cursor(CursorKey::Left),
        ];
        for (i, button) in script.into_iter().cycle().take(40).enumerate() {
            if i == 38 {
                scene.puzzle.solve().expect("a solution");
            }
            scene.press(0, 0, button);

            let colours = ThemeSet::builtin()
                .resolve(theme, "Slant", scene.puzzle.palette())
                .expect("built-in themes cover every game");
            let (w, h) = (scene.canvas.width(), scene.canvas.height());
            let mut fresh = Canvas::new(w, h, &colours).expect("a size");
            scene.puzzle.force_redraw();
            scene.puzzle.redraw(&mut fresh);
            assert!(
                scene.canvas.pixmap() == fresh.pixmap(),
                "{theme}, step {i} at scale {scale}"
            );
        }
    }
}

/// Numbers and pencil marks of all kinds. `keys` are typed into the squares, `!` at the
/// start for pencil marks.
fn solo_played(theme: &str, scale: f64, id: &str, keys: &[((i32, i32), &str)]) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(id).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Solo", setup, scale);
    for &(at, keys) in keys {
        let (button, keys) = match keys.strip_prefix('!') {
            Some(keys) => (MouseButton::Right, keys),
            None => (MouseButton::Left, keys),
        };
        for key in keys.chars() {
            solo_click(&mut scene, at, button);
            scene.press(0, 0, Button::key(key));
        }
    }
    scene
}

/// Clicks on a square.
fn solo_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let middle = |v: i32| ts / 2 + ts * v + ts / 2;
    let button = Button::mouse(button, MouseAction::Press);
    scene.press(middle(x), middle(y), button);
}

#[test]
fn solo() {
    let mut scene = Scene::id("Solo", "3x3db#1");
    check("solo-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("solo-solved", &scene.canvas);
    check("solo-icon", &Scene::icon("Solo", 1.0).canvas);
    check("solo-jigsaw", &Scene::id("Solo", "9jdb#1").canvas);
    check("solo-jigsaw-killer", &Scene::id("Solo", "7jk#1").canvas);
    // With letters.
    check("solo-4x4", &Scene::id("Solo", "4x4x#1").canvas);
}

/// An X puzzle with wrong and right numbers, and a square selected for a number and for
/// pencil marks.
#[test]
fn solo_looks() {
    const ID: &str = "2x3x:b2b1h4f3h3b5b";
    let keys = [
        // The second 1 in the row, and the second 4 on a diagonal.
        ((0, 0), "1"),
        ((3, 0), "4"),
        ((1, 1), "1"),
        ((3, 3), "4"),
        ((4, 3), "1"),
        ((0, 1), "!123456"),
        ((3, 1), "!56"),
        ((2, 1), "!346"),
        ((4, 4), "!12345"),
    ];
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 2.0)] {
            let name = |look: &str| format!("solo-{size}{look}-{theme}");
            let mut scene = solo_played(theme, scale, ID, &keys);
            solo_click(&mut scene, (3, 1), MouseButton::Left);
            check(&name("looks"), &scene.canvas);
            solo_click(&mut scene, (4, 4), MouseButton::Right);
            check(&name("pencil"), &scene.canvas);
        }
    }
}

/// Cages with right and wrong sums, and the pencil marks in them.
#[test]
fn solo_killer_looks() {
    let keys = [
        ((0, 0), "1"),
        ((1, 0), "2"),
        ((0, 1), "3"),
        ((3, 0), "9"),
        ((4, 0), "8"),
        ((5, 0), "7"),
        ((2, 3), "!123456789"),
        ((3, 3), "!123456789"),
        ((4, 3), "!12"),
        ((5, 3), "!2468"),
        ((6, 4), "!56789"),
        ((7, 4), "!123"),
        ((8, 4), "!1234567"),
        ((2, 4), "!12345"),
        ((3, 4), "!1234567"),
        ((4, 4), "5"),
    ];
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 2.0)] {
            let mut scene = solo_played(theme, scale, "3x3k#1", &keys);
            solo_click(&mut scene, (2, 0), MouseButton::Left);
            check(&format!("solo-{size}killer-{theme}"), &scene.canvas);
        }
    }
}

/// A frame of the flash.
#[test]
fn solo_flash() {
    for theme in ["classic", "light", "dark"] {
        let keys = [((3, 3), "2")];
        let id = "2x2x:1_2_3_4_4_3_2_1_2_1_4_3_3_4_1a";
        let mut scene = solo_played(theme, 1.0, id, &keys);
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // The first of three parts of 0.4 seconds.
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("solo-flash-{theme}"), &scene.canvas);
    }
}

/// Trees with room around them for every kind of mistake.
const TENTS: &str = "6x5:abgbgbc,1,0,1,2,0,1,1,0,1,2,1";

/// A tent with its tree; tents that touch at a corner and at an edge, one of
/// them without a tree; a tree without room for a tent; grass, empty squares and
/// wrong numbers.
fn tents_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(TENTS).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Tents", setup, scale);
    let ts = scene.puzzle.tilesize();
    let mut click = |(x, y): (i32, i32), button| {
        let (x, y) = (ts * (x + 1), ts * (y + 1));
        for action in [MouseAction::Press, MouseAction::Release] {
            scene.press(x, y, Button::mouse(button, action));
        }
    };
    for at in [(0, 0), (1, 2), (2, 3), (4, 3), (4, 4)] {
        click(at, MouseButton::Left);
    }
    for at in [(3, 0), (5, 0), (4, 1), (0, 4)] {
        click(at, MouseButton::Right);
    }
    scene
}

#[test]
fn tents() {
    let mut scene = Scene::id("Tents", "8x8de#1");
    check("tents-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("tents-solved", &scene.canvas);
    check("tents-icon", &Scene::icon("Tents", 1.0).canvas);
}

/// Mistakes, with the cursor on an empty square, on grass and on a tent.
#[test]
fn tents_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            let name = |look: &str| format!("tents-{size}{look}-{theme}");
            let mut scene = tents_played(theme, scale);
            check(&name("looks"), &scene.canvas);
            // From the top left corner.
            let mut cursor = |keys: &[CursorKey], on: &str| {
                for &key in keys {
                    scene.press(0, 0, Button::cursor(key));
                }
                check(&name(&format!("cursor-{on}")), &scene.canvas);
            };
            cursor(&[CursorKey::Down], "blank");
            cursor(&[CursorKey::Down; 3], "grass");
            cursor(&[CursorKey::Right, CursorKey::Right, CursorKey::Up], "tent");
        }
    }
}

/// While dragging with the right button, and a frame of the flash.
#[test]
fn tents_moving() {
    for theme in ["classic", "light", "dark"] {
        let mut scene = tents_played(theme, 1.0);
        let mouse = |action| Button::mouse(MouseButton::Right, action);
        scene.press(32, 64, mouse(MouseAction::Press));
        scene.press(4 * 32, 64, mouse(MouseAction::Drag));
        check(&format!("tents-drag-{theme}"), &scene.canvas);

        // The last tent of a small puzzle.
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x4:_jab,1,1,0,1,1,1,0,1").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Tents", setup, 1.0);
        for (x, y) in [(1, 0), (3, 1), (0, 3)] {
            let (x, y) = (32 * (x + 1), 32 * (y + 1));
            for action in [MouseAction::Press, MouseAction::Release] {
                let button = Button::mouse(MouseButton::Left, action);
                scene.puzzle.process_key(x, y, button);
            }
        }
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // Trees and tents are away for the first third of 0.3 seconds.
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("tents-flash-{theme}"), &scene.canvas);
    }
}

/// Heights 3 and 4 given in the first square and the last.
const TOWERS: &str = "4:2//1/3//2/3/1/3//2/2/2/3//1,3n4";

/// Towers of all heights, one of them twice in a row, pencil marks, and numbers that
/// are wrong or marked as done.
fn towers_played(theme: &str, scale: f64, is_3d: bool) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(TOWERS).expect("a valid ID");
        p.new_game();
        let mut prefs = p.get_config(ConfigKind::Prefs).expect("preferences").items;
        for item in &mut prefs {
            if let ConfigValue::Choices { selected, .. } = &mut item.value {
                *selected = usize::from(is_3d);
            }
        }
        p.set_config(ConfigKind::Prefs, &prefs).expect("accepted");
    };
    let mut scene = Scene::new_in(theme, "Towers", setup, scale);
    for (at, button, keys) in [
        ((1, 0), MouseButton::Left, "2"),
        ((2, 0), MouseButton::Left, "1"),
        ((3, 0), MouseButton::Left, "4"),
        ((0, 1), MouseButton::Left, "4"),
        ((1, 1), MouseButton::Left, "4"),
        ((0, 3), MouseButton::Left, "1"),
        ((2, 1), MouseButton::Right, "1"),
        ((2, 1), MouseButton::Right, "2"),
        ((2, 1), MouseButton::Right, "3"),
        ((3, 1), MouseButton::Right, "2"),
        ((0, 2), MouseButton::Right, "1"),
        ((0, 2), MouseButton::Right, "2"),
        ((0, 2), MouseButton::Right, "3"),
        ((0, 2), MouseButton::Right, "4"),
        // A number to the left, and one below.
        ((-1, 2), MouseButton::Left, ""),
        ((2, 4), MouseButton::Left, ""),
    ] {
        towers_click(&mut scene, at, button);
        for key in keys.chars() {
            scene.press(0, 0, Button::key(key));
        }
    }
    scene
}

/// Clicks low in a square, where no other tower reaches.
fn towers_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let border = ts * 9 / 8;
    let button = Button::mouse(button, MouseAction::Press);
    scene.press(
        border + ts * x + ts / 2,
        border + ts * y + ts * 5 / 8,
        button,
    );
}

#[test]
fn towers() {
    let mut scene = Scene::id("Towers", "5de#1");
    check("towers-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("towers-solved", &scene.canvas);
    check("towers-icon", &Scene::icon("Towers", 1.0).canvas);
}

/// Squares selected for a height and for pencil marks, as towers and as digits.
#[test]
fn towers_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 2.0)] {
            for (kind, is_3d) in [("3d", true), ("2d", false)] {
                let name = |look: &str| format!("towers-{size}{kind}-{look}-{theme}");
                let mut scene = towers_played(theme, scale, is_3d);
                towers_click(&mut scene, (1, 1), MouseButton::Left);
                check(&name("looks"), &scene.canvas);
                towers_click(&mut scene, (0, 2), MouseButton::Right);
                check(&name("pencil"), &scene.canvas);
            }
        }
    }
}

/// A frame of the flash.
#[test]
fn towers_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            // Only the first height isn't given.
            p.game_id("3:///////////,a2_3_2_3_1_3_1_2")
                .expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Towers", setup, 1.0);
        towers_click(&mut scene, (0, 0), MouseButton::Left);
        scene.puzzle.process_key(0, 0, Button::key('1'));
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // The first of three parts of 0.4 seconds.
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("towers-flash-{theme}"), &scene.canvas);
    }
}

/// From A at the bottom left through a loose given curve to B at the bottom right.
const TRACKS: &str = "7x5:g3t5eC,3,5,3,2,5,4,S3,5,7,6,2,S5";

/// A middle or, with a side, a point near an edge of a square.
fn tracks_point(scene: &Scene, (x, y): (i32, i32), side: (i32, i32)) -> (i32, i32) {
    let ts = scene.puzzle.tilesize();
    let tile = ts / 6 * 6;
    let border = if tile / 8 <= 5 {
        (ts % 6).min(tile / 8)
    } else {
        tile / 8
    };
    let middle = |x: i32| border + (x + 1) * tile + tile / 2;
    let far = tile * 2 / 5;
    (middle(x) + side.0 * far, middle(y) + side.1 * far)
}

/// The player's and the given track, crosses, and wrong tracks and numbers.
fn tracks_played(theme: &str, scale: f64) -> Scene {
    use MouseButton::{Left, Right};
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(TRACKS).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Train Tracks", setup, scale);
    for (square, side, button) in [
        // The track from A to the given curve.
        ((1, 3), (0, 1), Left),
        ((1, 3), (0, -1), Left),
        ((1, 2), (0, -1), Left),
        // A loop.
        ((3, 2), (1, 0), Left),
        ((3, 2), (0, 1), Left),
        ((4, 3), (-1, 0), Left),
        ((4, 3), (0, -1), Left),
        // Squares, one too many in the fourth column.
        ((2, 1), (0, 0), Left),
        ((3, 1), (0, 0), Left),
        ((5, 0), (0, 1), Left),
        // Crosses.
        ((0, 2), (0, 0), Right),
        ((0, 3), (0, 0), Right),
        ((2, 4), (0, 0), Right),
        ((2, 2), (0, 1), Right),
        ((1, 0), (1, 0), Right),
    ] {
        let (x, y) = tracks_point(&scene, square, side);
        scene.press(x, y, Button::mouse(button, MouseAction::Press));
        scene.press(x, y, Button::mouse(button, MouseAction::Release));
    }
    scene
}

#[test]
fn tracks() {
    let mut scene = Scene::id("Train Tracks", "8x8de#1");
    check("traintracks-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("traintracks-solved", &scene.canvas);
    check("traintracks-icon", &Scene::icon("Train Tracks", 1.0).canvas);
}

/// Everything on the board, and the cursor in a square and on edges.
#[test]
fn tracks_looks() {
    use CursorKey::{Down, Right};
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 4.0)] {
            let name = |look: &str| format!("traintracks-{size}{look}-{theme}");
            let mut scene = tracks_played(theme, scale);
            check(&name("looks"), &scene.canvas);
            let mut cursor = |keys: &[CursorKey], on: &str| {
                for &key in keys {
                    scene.press(0, 0, Button::cursor(key));
                }
                check(&name(&format!("cursor-{on}")), &scene.canvas);
            };
            // The first one shows it in the top left corner.
            cursor(&[Right], "square");
            cursor(&[Down, Down, Down], "edge");
            cursor(&[Down, Right, Right], "track");
        }
    }
}

/// Dragging, to mark squares with and without a track and to clear them.
#[test]
fn tracks_drag() {
    use MouseButton::{Left, Right};
    for theme in ["classic", "light", "dark"] {
        for (look, button, from, to) in [
            ("on", Left, (4, 1), (6, 1)),
            ("off", Left, (2, 1), (5, 1)),
            ("cross", Right, (6, 3), (6, 0)),
            ("uncross", Right, (0, 2), (0, 3)),
        ] {
            let mut scene = tracks_played(theme, 1.0);
            for (at, action) in [(from, MouseAction::Press), (to, MouseAction::Drag)] {
                let (x, y) = tracks_point(&scene, at, (0, 0));
                scene.press(x, y, Button::mouse(button, action));
            }
            check(&format!("traintracks-drag-{look}-{theme}"), &scene.canvas);
        }
    }
}

/// The flash halfway along a finished track.
#[test]
fn tracks_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x4:h6e9a,3,2,S2,3,2,4,S2,2")
                .expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Train Tracks", setup, 1.0);
        for (square, side) in [
            ((0, 0), (0, 1)),
            ((0, 0), (1, 0)),
            ((1, 0), (0, 1)),
            ((1, 1), (1, 0)),
            ((2, 1), (1, 0)),
            ((3, 1), (0, 1)),
            ((3, 2), (0, 1)),
        ] {
            let (x, y) = tracks_point(&scene, square, side);
            for action in [MouseAction::Press, MouseAction::Release] {
                let button = Button::mouse(MouseButton::Left, action);
                scene.puzzle.process_key(x, y, button);
            }
        }
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // Halfway through 0.5 seconds.
        scene.puzzle.timer(0.25);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("traintracks-flash-{theme}"), &scene.canvas);
    }
}

#[test]
fn twiddle() {
    let mut scene = Scene::id("Twiddle", "3x3n2#1");
    check("twiddle-start", &scene.canvas);
    // At 48 pixels, square (x, y) starts at (24 + 48x, 24 + 48y). The
    // centre of the first block.
    scene.click(72, 72);
    check("twiddle-after-move", &scene.canvas);
    check("twiddle-icon", &Scene::icon("Twiddle", 1.0).canvas);
}

/// Orientation triangles with the keyboard cursor, then a block partway
/// through its turn, whose edges change shade.
#[test]
fn twiddle_orientable() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            p.game_id("4x4n3o#1").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Twiddle", setup, 1.0);
        scene.press(0, 0, Button::cursor(CursorKey::Right));
        check(&format!("twiddle-cursor-{theme}"), &scene.canvas);
        scene
            .puzzle
            .process_key(0, 0, Button::cursor(CursorKey::Select));
        scene.puzzle.timer(0.06);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("twiddle-turning-{theme}"), &scene.canvas);
    }
}

/// Rooms in rows of three, four and three squares, and one behind each mirror.
const UNDEAD: &str = "5x3:4,4,4,cLeRcLa,1,2,1,3,2,2,1,1,0,2,4,1,2,3,2,2";

/// All monsters, pencil marks, and numbers that are wrong or marked as done.
fn undead_played(theme: &str, scale: f64) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(UNDEAD).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Undead", setup, scale);
    for (at, button, keys) in [
        ((0, 0), MouseButton::Left, "g"),
        ((1, 0), MouseButton::Left, "v"),
        ((2, 0), MouseButton::Left, "z"),
        ((0, 2), MouseButton::Left, "g"),
        ((4, 2), MouseButton::Left, "g"),
        ((0, 1), MouseButton::Right, "g"),
        ((0, 1), MouseButton::Right, "v"),
        ((0, 1), MouseButton::Right, "z"),
        ((1, 1), MouseButton::Right, "g"),
        ((1, 1), MouseButton::Right, "z"),
        ((2, 1), MouseButton::Right, "v"),
        // Numbers above and to the right.
        ((1, -1), MouseButton::Left, ""),
        ((5, 1), MouseButton::Left, ""),
    ] {
        undead_click(&mut scene, at, button);
        for key in keys.chars() {
            scene.press(0, 0, Button::key(key));
        }
    }
    scene
}

fn undead_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let button = Button::mouse(button, MouseAction::Press);
    let middle = ts / 4 + ts / 2;
    scene.press(ts * (x + 1) + middle, ts * (y + 2) + middle, button);
}

#[test]
fn undead() {
    let mut scene = Scene::id("Undead", "4x4dn#1");
    check("undead-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("undead-solved", &scene.canvas);
    check("undead-icon", &Scene::icon("Undead", 1.0).canvas);
}

/// Squares selected for a monster and for pencil marks, and letters.
#[test]
fn undead_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 2.0)] {
            let name = |look: &str| format!("undead-{size}{look}-{theme}");
            let mut scene = undead_played(theme, scale);
            undead_click(&mut scene, (2, 0), MouseButton::Left);
            check(&name("looks"), &scene.canvas);
            undead_click(&mut scene, (0, 1), MouseButton::Right);
            scene.press(0, 0, Button::key('c'));
            check(&name("pencil"), &scene.canvas);
            if size.is_empty() {
                scene.press(0, 0, Button::key('a'));
                scene.press(0, 0, Button::key('c'));
                check(&name("letters"), &scene.canvas);
            }
        }
    }
}

/// A frame of the flash.
#[test]
fn undead_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            // The solution is part of the puzzle, but for one ghost.
            p.game_id("3x3:2,1,1,GLaRVZLRL,0,1,1,0,3,2,0,0,0,0,1,1")
                .expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Undead", setup, 1.0);
        undead_click(&mut scene, (2, 0), MouseButton::Left);
        scene.puzzle.process_key(0, 0, Button::key('g'));
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // The second of five parts of 0.7 seconds.
        scene.puzzle.timer(0.2);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("undead-flash-{theme}"), &scene.canvas);
    }
}

/// Lines that cross and lines that don't, and points with up to four lines.
const UNTANGLE: &str = "9:0-1,0-3,0-4,1-2,1-5,2-6,3-4,3-7,4-8,5-6,5-8,6-7,7-8";

/// Untangle with its preferences set, and the middle of its points at first.
fn untangle_scene(theme: &str, scale: f64, shows_crossed: bool, has_numbers: bool) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(UNTANGLE).expect("a valid ID");
        p.new_game();
        let mut prefs = p.get_config(ConfigKind::Prefs).expect("preferences").items;
        // The first is the mid-end's.
        for (item, to) in prefs[2..].iter_mut().zip([shows_crossed, has_numbers]) {
            match &mut item.value {
                ConfigValue::Bool(value) => *value = to,
                ConfigValue::Choices { selected, .. } => *selected = usize::from(to),
                ConfigValue::String(_) => unreachable!("no text"),
            }
        }
        p.set_config(ConfigKind::Prefs, &prefs).expect("accepted");
    };
    Scene::new_in(theme, "Untangle", setup, scale)
}

#[test]
fn untangle() {
    let mut scene = Scene::id("Untangle", "10#1");
    check("untangle-start", &scene.canvas);
    scene.puzzle.solve().expect("generated here");
    scene.puzzle.timer(1.0);
    scene.puzzle.redraw(&mut scene.canvas);
    check("untangle-solved", &scene.canvas);
    check("untangle-icon", &Scene::icon("Untangle", 1.0).canvas);
}

/// Points as circles and as numbers: one that is moved, those joined to it, and one
/// selected with the keyboard; and lines that cross.
#[test]
fn untangle_looks() {
    use CursorKey::{Down, Select};
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 2.0)] {
            for (points, has_numbers) in [("points", false), ("numbers", true)] {
                let name = |look: &str| format!("untangle-{size}{points}-{look}-{theme}");
                let mut scene = untangle_scene(theme, scale, has_numbers, has_numbers);
                // The second point, then the first moved into the middle.
                scene.press(0, 0, Button::key('\t'));
                scene.press(0, 0, Button::key('\t'));
                check(&name("cursor"), &scene.canvas);
                scene.press(0, 0, Button::key('\t').with(Modifiers::SHIFT));
                for key in [Select, Down, Down, Down] {
                    scene.press(0, 0, Button::cursor(key));
                }
                check(&name("drag"), &scene.canvas);
            }
        }
    }
}

/// Both backgrounds of the flash.
#[test]
fn untangle_flash() {
    for theme in ["classic", "light", "dark"] {
        for (frame, time) in [(1, 0.01), (2, 0.08)] {
            let setup = |p: &mut dyn Puzzle| {
                p.game_id("4:0-2,1-3").expect("a valid ID");
                p.new_game();
            };
            let mut scene = Scene::new_in(theme, "Untangle", setup, 1.0);
            // The first point goes across the other line.
            for key in [CursorKey::Select, CursorKey::Select]
                .into_iter()
                .chain([CursorKey::Down; 4])
                .chain([CursorKey::Select])
            {
                scene.puzzle.process_key(0, 0, Button::cursor(key));
            }
            assert_eq!(scene.puzzle.status(), GameStatus::Won);
            scene.puzzle.timer(time);
            scene.puzzle.redraw(&mut scene.canvas);
            check(&format!("untangle-flash{frame}-{theme}"), &scene.canvas);
        }
    }
}

/// The 4 in the last square is given.
const UNEQUAL: &str = "4:0D,0,0L,0,0,0,0,0,0D,0U,0R,0,0,0,0,4";
/// 3 and 5 are given.
const ADJACENT: &str =
    "5a:0D,0D,0,0R,0L,0U,0RU,0L,0,3,0,0,0,0RD,0LD,0R,0LRD,0LRD,0LRU,0LU,0,0U,5U,0,0";

/// Wrong numbers, signs or bars, one of them marked as done, and pencil marks.
fn unequal_played(theme: &str, scale: f64, id: &str) -> Scene {
    let setup = |p: &mut dyn Puzzle| {
        p.game_id(id).expect("a valid ID");
        p.new_game();
    };
    let mut scene = Scene::new_in(theme, "Unequal", setup, scale);
    for (at, button, keys) in [
        ((0, 0), MouseButton::Left, "1"),
        ((0, 1), MouseButton::Left, "2"),
        ((1, 0), MouseButton::Left, "1"),
        ((2, 0), MouseButton::Left, "3"),
        ((1, 2), MouseButton::Left, "4"),
        // Next to the 3 without a bar, and next to the 5 with one.
        ((3, 0), MouseButton::Left, "2"),
        ((2, 3), MouseButton::Left, "2"),
        ((1, 1), MouseButton::Right, "1"),
        ((1, 1), MouseButton::Right, "2"),
        ((1, 1), MouseButton::Right, "3"),
        ((0, 2), MouseButton::Right, "1"),
        ((0, 2), MouseButton::Right, "2"),
        ((0, 2), MouseButton::Right, "3"),
        ((0, 2), MouseButton::Right, "4"),
        ((3, 1), MouseButton::Right, "2"),
    ] {
        unequal_click(&mut scene, at, button);
        for key in keys.chars() {
            scene.press(0, 0, Button::key(key));
        }
    }
    scene
}

/// Clicks on a square.
fn unequal_click(scene: &mut Scene, (x, y): (i32, i32), button: MouseButton) {
    let ts = scene.puzzle.tilesize();
    let middle = |v: i32| ts / 2 + v * (ts + ts / 2) + ts / 2;
    let button = Button::mouse(button, MouseAction::Press);
    scene.press(middle(x), middle(y), button);
}

/// Marks the sign or bar to the right of a square as done.
fn unequal_mark(scene: &mut Scene, (x, y): (i32, i32)) {
    let ts = scene.puzzle.tilesize();
    let left = |v: i32| ts / 2 + v * (ts + ts / 2);
    let button = Button::mouse(MouseButton::Left, MouseAction::Press);
    scene.press(left(x) + ts + ts / 4, left(y) + ts / 2, button);
}

#[test]
fn unequal() {
    let mut scene = Scene::id("Unequal", "5de#1");
    check("unequal-start", &scene.canvas);
    scene.puzzle.solve().expect("always solvable");
    scene.puzzle.redraw(&mut scene.canvas);
    check("unequal-solved", &scene.canvas);
    check("unequal-icon", &Scene::icon("Unequal", 1.0).canvas);
}

/// Squares selected for a number and for pencil marks, with signs and with bars.
#[test]
fn unequal_looks() {
    for theme in ["classic", "light", "dark"] {
        for (size, scale) in [("", 1.0), ("large-", 3.0)] {
            for (kind, id, done) in [("signs", UNEQUAL, (1, 0)), ("bars", ADJACENT, (3, 0))] {
                let name = |look: &str| format!("unequal-{size}{kind}-{look}-{theme}");
                let mut scene = unequal_played(theme, scale, id);
                unequal_mark(&mut scene, done);
                unequal_click(&mut scene, (2, 0), MouseButton::Left);
                check(&name("looks"), &scene.canvas);
                unequal_click(&mut scene, (1, 1), MouseButton::Right);
                check(&name("pencil"), &scene.canvas);
            }
        }
    }
}

/// A frame of the flash.
#[test]
fn unequal_flash() {
    for theme in ["classic", "light", "dark"] {
        let setup = |p: &mut dyn Puzzle| {
            // Only the first number isn't given.
            p.game_id("3:0,2,3D,2,3R,1,3R,1,2").expect("a valid ID");
            p.new_game();
        };
        let mut scene = Scene::new_in(theme, "Unequal", setup, 1.0);
        unequal_click(&mut scene, (0, 0), MouseButton::Left);
        scene.puzzle.process_key(0, 0, Button::key('1'));
        assert_eq!(scene.puzzle.status(), GameStatus::Won);
        // The first of three parts of 0.4 seconds.
        scene.puzzle.timer(0.05);
        scene.puzzle.redraw(&mut scene.canvas);
        check(&format!("unequal-flash-{theme}"), &scene.canvas);
    }
}

#[test]
fn unruly() {
    let mut scene = Scene::id("Unruly", "8x8dn#1");
    check("unruly-start", &scene.canvas);
    // At 32 pixels, square (x, y) starts at (16 + 32x, 16 + 32y).
    let at = |x: i32, y: i32| (16 + 32 * x + 10, 16 + 32 * y + 10);
    let press = |b| Button::mouse(b, MouseAction::Press);
    // The whole first row black (runs of three, too many blacks), the
    // second column white where it can be, and the cursor.
    for x in 0..8 {
        let (px, py) = at(x, 0);
        scene.press(px, py, press(MouseButton::Left));
    }
    for y in 1..8 {
        let (px, py) = at(1, y);
        scene.press(px, py, press(MouseButton::Right));
    }
    scene.press(0, 0, Button::cursor(CursorKey::Down));
    scene.press(0, 0, Button::cursor(CursorKey::Right));
    check("unruly-errors", &scene.canvas);
    check("unruly-icon", &Scene::icon("Unruly", 1.0).canvas);
}

/// Every game in the app's own themes: upstream's icon positions, which
/// show most of each game's colours.
#[test]
fn themes() {
    for theme in ["light", "dark"] {
        for game in [
            "Black Box",
            "Bridges",
            "Cube",
            "Dominosa",
            "Filling",
            "Flip",
            "Fifteen",
            "Flood",
            "Galaxies",
            "Guess",
            "Inertia",
            "Keen",
            "Light Up",
            "Magnets",
            "Map",
            "Mosaic",
            "Net",
            "Netslide",
            "Palisade",
            "Pattern",
            "Pearl",
            "Pegs",
            "Range",
            "Rectangles",
            "Same Game",
            "Signpost",
            "Singles",
            "Sixteen",
            "Slant",
            "Solo",
            "Tents",
            "Towers",
            "Train Tracks",
            "Twiddle",
            "Undead",
            "Untangle",
            "Unequal",
            "Unruly",
        ] {
            let scene = Scene::icon_in(theme, game, 1.0);
            check(&format!("{}-{theme}", game_key(game)), &scene.canvas);
        }
    }
}
