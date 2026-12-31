# Porting plan: Simon Tatham's puzzles (C) → puzzles-rs (Rust)

Companion to [c-codebase-analysis.md](c-codebase-analysis.md). Every
**[DECISION]** section was reviewed and decided on 2026-11-25. Each one
records the outcome and the rejected alternatives, and the log below
summarises them all.

## Decision log
| # | Topic | Status | Outcome |
|---|---|---|---|
| D1 | Compatibility with C | **Decided** 2026-11-25 | Two levels: engine I/O always identical to C; drawing identical only as a porting gate |
| D2 | Virtual workspace | **Decided** 2026-11-25 | Root becomes a virtual workspace; `src/main.rs` removed |
| D3 | Games crate granularity | **Decided** 2026-11-25 | One `puzzles-games` crate, module + cargo feature per game |
| D4 | Move representation | **Decided** 2026-11-25 | Typed moves in the `Game` trait; byte-identical text encoding for saves |
| D5 | Dependencies | **Decided** 2026-11-25 | Prefer established crates over reimplementing; the only exception is code whose output must match C (D1 level 1), where a crate is allowed only for uniquely determined results proven by oracle tests. `sha1_smol` for SHA-1 |
| D6 | GUI stack | **Decided** 2026-11-25 | Puzzle canvas: `tiny-skia` pixmap (toolkit-independent). UI toolkit: `egui`/`eframe` |
| D7 | Theme architecture | **Decided** 2026-11-25 | Semantic palette specs, RGB only in TOML themes; `Filled` + bevel (`Highlight`/`Lowlight`) roles; one theme file styles canvas and app UI; files + hot reload now, in-app editor after release 1 (Phase 9) |
| — | Release-1 features | **Decided** 2026-11-25 | Foundation (§4.1–4.3) + one extra: the rules and controls side panel. Everything else in §4.4 comes after release 1 |
| — | Licensing | Default (MIT terms) | Keep `LICENCE` with all original copyright holders; add a Rust-port attribution line |
| — | Optional C features | **Decided** 2026-11-25 | Printing (PostScript/PDF) and a web/wasm build come after release 1. Puzzle editors, picture generators and `unfinished/` puzzles are out of scope |
| — | C source for oracle tests | **Decided** 2026-11-25 | Git submodule of upstream at `third_party/puzzles-c`, pinned to `616da16` |
| — | Fonts | **Decided** 2026-11-25 | Inter + JetBrains Mono (OFL), bundled, for both the puzzle canvas and the app UI; Noto Sans fallback added with localisation |
| — | CI script | **Decided** 2026-11-25 | `cargo xtask ci` (Rust `xtask` crate, no extra tools); GitHub Actions runs it |
| — | CI frequency | **Decided** 2026-11-25 | PRs run Ubuntu + Windows; macOS on demand (manual run or a local Mac); docs-only PRs skip CI; no test rerun after merge to `main` (see §6). Amended 2026-11-28: `main` builds without testing (`cargo xtask ci --build-only`) on each push so pull requests can restore its dependency cache (GitHub lets a PR restore only its own branch's or `main`'s caches, so every PR compiled ~240 crates from scratch, 10–15 minutes); only `main` saves caches; CI builds use line-tables-only debug info. Rejected: leaving PRs cold; cutting debug info only |
| — | Test optimisation | **Decided** 2026-12-28 | Tests are built with `opt-level = 1` (`[profile.test]`), our crates and the C reference alike, locally and in CI: running them took 7 to 9 of a CI job's 8 to 14 minutes. On a Mac with 4 test threads, the five slowest test files take about 20 s instead of 100 s, and rebuilding our crates for tests 41 s instead of 14 s. `cargo run` stays unoptimised. Rejected: level 2 (hardly faster, slower to build). Left for later: `cargo-nextest`, which halved the time again but is an extra tool and needs a separate step for doc tests |
| — | One comparison test program | **Decided** 2026-12-28 | The C comparison tests are the modules of one test program, `c-oracle/tests/parity.rs`, instead of one program per file: the C code and the ports are linked once, and the tests of all games share the threads. On the same CI runner, building and running them takes 212 s instead of 243 s on Ubuntu and 186 s instead of 215 s on Windows. After a change to a game its comparison test rebuilds about as fast as before (6.7 s, was 6.1 s, on a Mac); editing a comparison test takes 13 s to rebuild instead of 0.5 s. C's shared message buffers are behind a lock in the harness. Rejected: four programs (as fast in CI, quicker to rebuild, but the games need dividing into groups) |
| — | Porting style | **Decided** 2026-11-25 | Map C constructs to idiomatic Rust (types + traits, `Clone`/`Drop`, `Option`/`Result`, closures) with identical observable behaviour; idiomatic names with `#[doc(alias)]` to the C name. First applied to `dsf`: three types sharing a trait (see `CLAUDE.md`) |
| — | Latin solver API | **Decided** 2026-11-25 | Games plug in through a `LatinRules` trait (`deduce` per difficulty level, `is_valid`, `branch` for a fresh per-guess context, `None` = shared, replacing `ctxnew`/`ctxfree`); `Deduction` and `Outcome` enums replace C's int codes and `diff_impossible`/`ambiguous`/`unfinished`; solver reasoning text is ported now through a `SolverLog` (verbosity + recursion depth, replacing the `solver_show_working`/`solver_recurse_depth` globals), text parity checked in Phase 6. Rejected: a struct of closures; C's int codes; adding messages only in Phase 6 |
| — | tree234 container | **Decided** 2026-11-25 | `sorted-vec`'s `SortedSet` (re-exported as `puzzles_core::sorted_set`, plus a `find_rel` helper for `findrel234`/`findrelpos234`) where C uses positions; std `BTreeSet`/`BTreeMap` elsewhere. Rejected: `indexset` (O(log n), but far less established), a local Vec wrapper (D5 prefers a crate) |
| — | Mid-end drawing | **Decided** 2026-11-25 | Deferred redraws: the mid-end is a state machine that never draws by itself; events mark it dirty and the front end calls `redraw(&mut dyn DrawingApi)` (once per frame). The draw state is built in `new_game`/`size` as in C, without a drawing: blitters are plain handles a game creates freely, and the canvas allocates their pixels on first use. C's `interactive` flag (`drawing != NULL`) is set when the mid-end is created. Game logic is unaffected (checked: `interpret_move` reads only layout fields set in `new_drawstate`/`set_size`); mid-end-level draw sequences may differ from C (UI), game-level draw traces still match (D1 level 2). Rejected: drawing passed per call; mid-end owning the canvas |
| — | Mid-end ↔ front end | **Decided** 2026-11-25 | No callbacks: the seed is passed to `Midend::new`, and the front end reads `wants_timer()`, `is_dirty()` and a take-once game-ID-changed flag after each call (replacing `activate_timer`/`deactivate_timer`, `get_random_seed`, `midend_request_id_changes`). Rejected: a `FrontEnd` callback trait (callbacks can't use the borrowed mid-end, so they'd only set flags) |
| — | Phase 2 order | **Decided** 2026-11-25 | One PR each: core types (Button, config, presets, `palette!`, `DrawingApi` + blitter handles + `Drawing` helpers, rest of `misc.c`); `Game` trait + nullgame + Flip (game-level parity); mid-end + `dyn Puzzle` + save files and prefs; theme crate + Classic; CLI; Fifteen; Guess. Rejected: mid-end first, shaped by nullgame only |
| — | `Game` trait details | **Decided** 2026-11-26 | (a) `new_game` and `execute_move` take `&mut GameCtx`, which collects mid-end requests (Mines' `supersede_desc(desc, privdesc)`) for the mid-end to apply after the call; other games ignore it. Rejected: a take-once poll hook on the state (needs a `RefCell` in Mines' layout); a wrapper return type. (b) Capabilities are `bool` consts defaulting to false (`CAN_CONFIGURE`, `CAN_SOLVE`, `CAN_FORMAT_AS_TEXT_EVER`, `WANTS_STATUSBAR`, `IS_TIMED`; `CAN_PRINT`/`CAN_PRINT_IN_COLOUR` join with printing in Phase 9); C's `flags` int is `const FLAGS: GameFlags` (bitflags); a generic conformance test checks each const against its method. Rejected: one bitflags for everything. (c) nullgame lives in `puzzles-games` behind a `nullgame` feature, not in `default` or the registry. Rejected: a `puzzles_core::testing` module. (d) `decode_move` returns `Result<Move, MoveParseError>`, a unit error: a rejected move is an error for developers (tests, logs, tools), while users still see the mid-end's generic C message. Rejected: `Option` (same information, but not typed as an error); an error with a reason per game (messages C never had, which users wouldn't see) |
| — | Mid-end details | **Decided** 2026-11-26 | (a) `new_ui(Option<&State>)`: `None` is C's `new_ui(NULL)`, a UI used only to read and write preferences before or without a game; games handle it as C does. Rejected: a separate `Prefs` type (splits every C `game_ui`, and must mirror preference fields the UI changes at run time). (b) The mid-end never reads the environment: it takes `MidendOptions` (default params, extra presets, preferred tile size), which the front end or CLI fills from C's `<GAME>_DEFAULT`, `<GAME>_PRESETS` and `<GAME>_TILESIZE` with C's parsing, or later from settings; `<GAME>_COLOUR_n` is dropped (themes, D7). Rejected: `getenv` in the mid-end; dropping the hooks. (c) Undoing a New Game keeps the previous game as a typed snapshot (one struct: states, params, descriptions, aux, UI, timer) swapped back after C's same-params check, instead of C's serialise/deserialise round trip; the UI after the undo is the live one (UI may drift). Rejected: serialising like C |
| — | Classic theme details | **Decided** 2026-11-27 | (a) Classic reproduces C with the default background 0.9 grey (GTK 3, headless and web front ends; the oracle uses it too); Highlight/Lowlight are C's `game_mkhighlight` of it. Rejected: 0.8 (macOS), the system colour (Windows). (b) A theme's per-game overrides of palette entries (`[game.<name>.overrides]`, keyed by entry name) apply in that theme only and are not inherited by themes that extend it, so Classic's light-theme quirks don't leak into Dark; `Specific` keys (`[game.<name>]`) are inherited. Rejected: inheriting overrides. Consequence of "within float epsilon": colours are `f32` triples as in C, theme files accept a float triple besides CSS syntax, and Classic is written as float triples |
| — | CLI commands | **Decided** 2026-11-27 | (a) `generate <game> [ID] [-n N]` prints N descriptive game IDs, one per line, from a non-interactive mid-end: random seeds without an ID or with bare parameters; exactly one game for a seed or descriptive ID. Rejected: GTK's batch mode (seed numbering `abc`, `abc-1`, …, `--test-solve`, `--time-generation`, `--save`). (b) `solve <game> [ID…]` (IDs from the arguments, or stdin lines) prints the solved position as `text_format` when the game has one, otherwise the solve move string; `--move` always prints the move. The C standalone solvers' output (`-g`, `-v`) joins in Phase 6. Rejected: always the move string. (c) `roundtrip [FILE]` is C's `fuzzpuzz`: identify the game, load, size to `INT_MAX`, redraw with a null drawing, write the save file to stdout; errors to stderr, exit 1 |
| — | Threading | **Decided** 2026-11-26 | The desktop app runs puzzle generation on one worker thread ("Generating…" overlay, cancel discards the result; the ported generators are unchanged); moves, undo, solving, redraw and animation stay on the UI thread. Game states stay single-threaded with `Rc` for shared parts; only `Params: Send + 'static` is required, since `new_desc` takes params + seed and returns a string. The web build can generate in place. Rejected: `Arc` + `Send + Sync` states for off-thread solving (solving is fast, mostly from `aux`; revisit per game if one proves slow) |
| — | User presets | **Decided** 2026-11-27 | (a) User-defined presets live in their own hand-edited `presets.toml` in the per-OS config directory (next to user themes), which the app only reads, with hot reload. Rejected: a section of `settings.toml` (the app rewrites that file, losing comments and layout). (b) Entries are arrays of tables keyed by game (`[[flip]] title = "Big"`, `params = "6x6c"`); `params` is a C parameter string, parsed by the game's `decode_params` + `validate_params`; an entry with `presets = [...]` instead of `params` is a submenu; invalid entries are skipped with a warning, never a panic. Rejected: named per-game fields (`w = 6`, `type = "crosses"`), which need key names C doesn't have and break when a game's options change. (c) Menu order: built-in presets, then the file, then `<GAME>_PRESETS` (C appends extras after the built-ins); the env var keeps working for the CLI and C-style setups. (d) `MidendOptions::extra_presets` becomes a structured list (title, params string or submenu) instead of a C-syntax string; `from_lookup` parses `<GAME>_PRESETS` into it with C's parsing, so titles may contain `:` and TOML submenus need no `#` encoding. (e) Phase 3 reads the file only; "save current parameters as a preset" (editing the file with `toml_edit`, keeping comments) comes later with the Settings work |
| — | Canvas crate | **Decided** 2026-11-27 | The tiny-skia `DrawingApi` canvas (shapes, clipping, blitters, text, PNG output) is its own crate, `puzzles-canvas`, depending only on `puzzles-core` and `puzzles-theme`, with no egui. `puzzles-games` tests use it for canvas snapshots, `puzzles-cli` gains a `render` command (a game ID or save file to PNG, in a chosen theme and size; flags settled in the canvas PR), and later thumbnails and a web build reuse it. Rejected: `puzzles-desktop/src/canvas/` with the app as lib + bin (snapshot tests stuck in the desktop crate, and rendering from the CLI would pull in eframe) |
| — | Phase 3 order | **Decided** 2026-11-27 | One PR each, a playable game first: (1) `engine/extra-presets`: structured `MidendOptions::extra_presets`; (2) `ui/canvas`: `puzzles-canvas` (tiny-skia shapes, clip, blitters, `ab_glyph` text with bundled Inter + JetBrains Mono), Classic snapshots of Flip, Fifteen and Guess, `puzzles-cli render`; (3) `ui/shell`: eframe window with a playable game (game list, fluid resize + HiDPI, per-OS input table, timer and animation, status bar, toolbar + shortcuts, cancellable generation thread); (4) `ui/dialogs`: presets menu with `presets.toml`, custom-params/game-ID/seed dialogs from `ConfigItem`s, copy/paste IDs, settings with per-game prefs; (5) `ui/themes`: Light, Dark, Follow-system, egui `Visuals` from the theme, user themes + hot reload, theme lint, snapshots in every theme; (6) `ui/persistence`: `settings.toml`, `.sav` save/load, drag-and-drop, session restore, window state; (7) `ui/fullscreen`: full-screen, immersive mode, zoom and pan. Then manual play on two OSes. Rejected: themes before dialogs (a theme can't be judged without a playable game); one Phase 3 PR |
| — | Canvas details | **Decided** 2026-11-27 | The canvas draws for looks and simple code, not to copy a C front end (only draw traces are compared with C; pixels are compared with our own snapshots). (a) Text: bold Inter / JetBrains Mono, `size` = em height in pixels; `ALIGN_VCENTRE` puts the middle of the capital height at `y`, so all strings share a baseline; `ALIGN_VNORMAL` is the true baseline; advance widths plus kerning, no shaping; start and baseline on whole pixels. Rejected: GTK's centring of each string's ink box (text bobs between tiles). (b) Shapes: rectangles without anti-aliasing; one-pixel lines through pixel centres with square caps (both ends included); polygons, circles and thick lines (round caps) anti-aliased; rectangular clip; blitters copy pixels, off-canvas areas load as nothing. (c) Snapshots: PNGs in `puzzles-games/tests/snapshots/canvas/`, read and written with tiny-skia's PNG support; a pixel passes within ±2/255 per channel (anti-aliasing differs slightly between CPU architectures); `UPDATE_SNAPSHOTS=1` rewrites them, a failure writes `*.new.png`. Rejected: exact comparison (fails across architectures for no visible reason); `image` + `image-compare` (similarity scores aren't needed for a per-pixel check). (d) `Blitter` carries a liveness token (`Blitter::watch`), so the canvas frees a dropped blitter's pixels at the next `start_draw` |
| — | Desktop shell | **Decided** 2026-11-27 | (a) The app opens on a library screen (each game's name, upstream's one-line `DESCRIPTION`, its `OBJECTIVE` as a tooltip; both in the registry's `GameInfo`); a toolbar button (Cmd/Ctrl+G) returns to it, and the puzzle gets the whole window. Rejected: a game list in a side panel (takes width, and the rules panel will sit on the other side). (b) Toolbar icons from `egui-phosphor` (MIT). Rejected: `egui_material_icons`; text buttons. Because `egui-phosphor` 0.14 targets egui 0.36, the app uses eframe/egui 0.36 until it catches up. (c) eframe's wgpu renderer (Metal, DirectX 12, Vulkan). Rejected: glow (OpenGL, deprecated on macOS). (d) New Game is split: `Midend::begin_new_game` draws the seed and returns a `Send` `NewGameJob` (nothing else changes), `NewGameJob::run` calls the ported generator, `finish_new_game` installs the result unless the job is stale (another mid-end's, or params, game ID, loading or a later New Game changed what New Game means). `new_game` is the three in a row, so the C parity tests are unaffected. With `MidendOptions::defer_new_game`, New Game keys return `KeyResult::NewGame` instead of generating, because only the mid-end knows whether `n` is the game's own key. The app starts a thread per New Game; Cancel drops the result, but the thread runs on (no cancel points in the generators), so a generation that never ends keeps a core busy until the app quits. Amended 2026-11-28 (play test): a choice for the next game (parameters, a seed, a game ID) changes the mid-end's record of the shown game before generation, as in C; the mid-end now keeps the shown game's record (`Shown`) from the first such change until a game is installed, so save files, game IDs and the ID dialogs keep describing the game on screen while generating, and `Midend::cancel_new_game` (called by Cancel) puts the choice back. C's order of changes is unchanged. Rejected: generating on the UI thread for now. Also, chosen for the UI: Classic's light egui style until themes (PR 5); a bottom status bar; shortcuts Cmd (macOS) or Ctrl + N new, R restart, Z undo, Shift+Z (and Ctrl+Y off macOS) redo, G games, Q quit; Alt/Option-click is a middle click, and Ctrl-click a right click on macOS; only the canvas area that changed is uploaded. Amended 2026-11-28 (play test, where a narrow window cut off the toolbar's last buttons): below 560 pt the Type, Game and zoom menus show their icons alone (names in tooltips and for screen readers), and the window is at least 420 pt wide, so the whole toolbar always fits. (e) UI tests use `egui_kittest`: behaviour tests drive the real `PuzzlesApp` without a renderer, so they run in CI on every OS; a `screenshots` test renders the main screens with wgpu to `target/ui-screenshots/` for review (no pixel assertions; skipped without a GPU adapter). Toolbar buttons carry accessible names, which screen readers need too |
| — | Dialogs and presets | **Decided** 2026-11-27 | (a) Two toolbar dropdowns: **Type** (built-in presets, then `presets.toml`'s, then `<GAME>_PRESETS`'s, submenus, the current one ticked, "Custom…", problems with the file listed at the bottom) and **Game** ("Enter game ID…", "Enter random seed…", "Copy game ID", "Copy random seed", "Preferences…"), drawn with egui. Rejected: a native menu bar (`muda`): a second UI system to keep in sync and harder to test; it may come later for macOS's standard Window and Edit menus only. (b) Dialogs are egui modals generated from `ConfigItem`s; the game's error shows inside and the dialog stays open; OK on Custom or an ID starts the new game; Enter confirms, Esc cancels; buttons bottom right in the OS's order. (c) Files live in the app's own folder, `directories`' config dir plus `puzzles-rs` (macOS `~/Library/Application Support/puzzles-rs/`, Linux `~/.config/puzzles-rs/`, Windows `%APPDATA%\puzzles-rs\`): `presets.toml` and `prefs/<game>.conf` in C's format and C's naming, written through a temporary file. Rejected: sharing C's GTK folder. (d) Settings holds each game's preferences for now; global settings join it with themes (PR 5) and `settings.toml` (PR 6). (e) `presets.toml` is re-read when the Type menu opens if its modification time changed (`Midend::set_extra_presets` rebuilds the menu; `check_params` reports bad entries with their line). Rejected for now: a `notify` watcher (themes need one, and may bring it) |
| — | Custom dialog field order | **Decided** 2026-11-27 | Every Custom dialog lists Width before Height. In C only Mosaic lists Height first; its port swaps the two in `configure` and `custom_params`, and its parity test swaps C's items before comparing, with a comment. A UI difference only: game IDs, save files and generated puzzles are unaffected. Rejected: the front end reordering fields by their (English) labels, a heuristic that localisation would break |
| — | Themes in the app | **Decided** 2026-11-27 | (a) **Light** is a new flat theme (near-white background, soft greys, bevels close to the background, muted accents); Classic stays C's exact look. Rejected: Light as another name for Classic. (b) A dark theme must define every role and series (lint test). Colours it doesn't define itself, a game's `Specific` values and `Derived` entries, are computed as in the nearest light theme it extends, then **mirrored around the background in OKLab**: lightness maps piecewise linearly through (0 → 1), (light background → dark background), (1 → 0), hue and chroma kept, clamped to sRGB. Series are never mirrored. Poor results get per-game overrides after reviewing the snapshots. Rejected: adapting only `Specific` values and deriving from the dark values directly (Flip's "wrong" tiles, background × 1/3, would be near-black on a dark background). (c) One **Settings…** dialog (gear icon in the toolbar and the library): Appearance (theme: Follow system, Classic, Light, Dark and user themes; under Follow system, the light and the dark theme to use) and, with a game open, that game's preferences; Game ▸ Preferences… opens it too. Rejected: a separate Appearance menu. (d) `settings.toml` starts now with the theme choices; PR 6 adds window state and the rest. Rejected: forgetting the choice until PR 6. (e) User themes are `themes/*.toml` in the app folder, watched with `notify` and applied live. Rejected: polling modification times every second (idle wake-ups). Also: egui's colours start from its light or dark style by the theme's `dark` flag, with panels from the theme's background, text from ink and selection from `selected`, and an optional `[ui]` section overriding them; the lint test requires 4.5:1 contrast against the background for ink, clue and user entry, 3:1 for error and grid |
| — | Persistence | **Decided** 2026-11-27 | (a) **Window state** is eframe's: its `persistence` feature with `persistence_path` = `app.ron` in the app folder, which restores size, position, maximised and full-screen and moves the window back on screen if its monitor is gone; egui's own memory isn't kept. The file dialogs' folders live there too. Rejected: size and position in `settings.toml` (the app can't check monitors before the window exists, so a window could open off-screen); size only (the window doesn't return to its place). (b) **Session restore** keeps every game: `sessions/<game>.sav` in the app folder (a C save file); opening a game from the library resumes it, and `settings.toml`'s `last_game` reopens the last screen (a game or the library) at launch. A finished game resumes as it is; a file that won't load starts a new game and says why. Rejected: the last game only; Linux's XDG state folder (one app folder on every OS). (c) A session is written about a second after the game changes (moves, undo, new game, solve, restart, loading, preferences; the timer alone doesn't count), when the app leaves the game and on exit; a crash loses at most that second. Rejected: only on leaving and exit; eframe's 30-second save hook. (d) **Save…** and **Load…** in the Game menu (Cmd/Ctrl+S, Cmd/Ctrl+O; Load also in the library) open `egui-file-dialog` dialogs listing `.sav` files, starting in Documents. Being in-process, the dialog makes macOS ask once per protected folder (Documents, Desktop, Downloads) to let the app in; accepted, since a packaged app remembers the answer. Rejected: starting in the home folder (saves would land there by default, and the sidebar folders still ask); native dialogs on macOS only. Loading another game's file switches to that game and becomes its session; a file dropped on the window or named on the command line (`puzzles game.sav`) does the same. Files over 16 MiB are refused. Rejected: native dialogs (`rfd`): not themed, and UI tests can't drive them. macOS's "Open With" (Apple events) comes with packaging |
| — | Full screen, immersive, zoom | **Decided** 2026-11-27 | (a) **Full screen** (F11 on Windows and Linux, Ctrl+Cmd+F on macOS) and **immersive mode** (Cmd/Ctrl+Shift+F) are independent toggles, each with a toolbar button; immersive works in a window too. Full screen has a button on the library screen too (amended 2026-12-25: on macOS 27.2 beta the pointer at the top of the screen no longer brings the menu bar and the window's buttons, in other apps either, so the library had no visible way out). eframe remembers full screen (`app.ron`), `settings.toml` immersive mode. Rejected: immersive implying full screen; immersive only in full screen. (b) Immersive mode hides the toolbar and status bar; the toolbar comes back over the puzzle while the pointer is near the top edge or over it, while a menu or dialog is open, and for 1.5 s after the immersive shortcut or an Escape the game didn't use (the mid-end's `Unused`: Filling, Pearl and Rect keep Escape to cancel); the status line is a quiet overlay that clicks pass through. In macOS full screen, where the top of the screen shows the system's menu bar and title bar over the window, the toolbar and its band sit 32 points lower. Rejected: Escape always to the toolbar; never. (c) **Zoom** is a factor over fit to window, 1× to 4× in steps of 1.25× (Cmd/Ctrl with = or +, -, 0; a zoom menu showing the percentage), and pinch or Cmd/Ctrl+wheel around the pointer. The puzzle is laid out again in the larger area, so the game redraws it crisp; the canvas is capped at 32 megapixels (128 MiB; amended 2026-11-28 after the play test, where a 4096-pixel side cap stopped zoom at 137% in a maximised Retina window) and the GPU's largest texture side. The zoom stays over New Game and resets when the game changes; it isn't saved. egui's own keyboard UI zoom is off. Rejected: zooming below fit; scaling the texture. (d) **Panning**: the wheel, trackpad and solid scroll bars beside the puzzle (never over it, so clicks on them don't reach the game); every mouse button stays the game's. Rejected: Space-drag (Space is a cursor key in many games); a hand tool |
| — | One palette entry per job | **Decided** 2026-12-24 | Every port looks for C colours that do several jobs, such as a bevel edge that also fills arrows or the cursor, and for text drawn on more than one background. The port proposes splitting them into palette entries of their own, and the user decides per game (recipe step 4 in §7). Classic keeps C's look: `Pair::with_c_colours` and `theme_parity.rs` map the new entries back to C's indices. Done for Mosaic (clue text per square colour), Sixteen (arrows and cursor), Twiddle (orientation triangles), Flood (cursor and next-move dot), Pegs (holes, and the cursor on a hole), Same Game (the cursor on a coloured, an empty and a selected square), Black Box (the cursor on an arena square and around a ball, and the cross over a wrong ball), Netslide (the cursor, the centre, and the outlines of powered wires, barriers and boxes), Cube (the solid's white faces, blue faces and edges), Inertia (grid lines, stop circles, the glint on mines and both flashes), Net (the cursor on an unlocked and a locked tile, the source, and the outlines of powered wires, wires with errors, barriers and boxes), Range (black squares, numbers, dots, the flash, and the cursor on a black and on a wrong black square), Filling (the clues, and since 2026-12-27 the borders), Palisade (the clues and the cursor), Map (the borders, the numbers and the cursor, each on coloured and on uncoloured regions), Bridges (the crosses, and the numbers on plain and locked islands and under the cursor), Dominosa (the highlighted numbers on dominoes, and the cursor on and off dominoes), Tents (the numbers, wrong numbers, the cursor on and off grass, and the outline of warnings), Magnets (the signs on dominoes, those of equal poles that touch, and signs, wrong signs and question marks at the cursor), Rectangles (the cursor on a finished rectangle, and the grid), Galaxies (the outlines of dots, the grid lines in black regions, and the cursor on a black region, a white dot and a black dot), Light Up (the numbers, wrong numbers, the outline of lights, the spots on dark and lit squares, the flash, and the cursor on a lit and on a black square), Pattern (the cursor on a white and on a black square), Tracks (the crosses, and those that a drag adds or clears), Undead (the outlines, eyes and hair of monsters), Untangle (the four looks of points shown as numbers), Towers (the numbers and given heights, and the two sides of towers), Unequal (the bars of Adjacent mode), Keen (the clues, and the lines around blocks), Singles (the numbers, the circles, and the cursor on a black square) and Solo (the lines around blocks, and the sums of cages); not needed for Slant, whose flash shares the grid's colour, nor for Signpost, whose arrows, star, dots and dragged arrow share one; not worth it for the flash frames of Unruly, Sixteen, Twiddle and Same Game, which share the bevel colours, nor for Flood's, which shares the lines' colour, nor for Black Box's, which hides the balls in the background colour. |
| — | Graphics fixes per game | **Decided** 2026-12-25 | A port may improve C's graphics, as D1 level 2 allows, but only after its drawing matches C. The play test looks for what C draws badly on today's screens, such as lines that stay one pixel wide in a large window. The port proposes each fix with before and after pictures, and the user decides per game (recipe step 8 in §7). Where possible a fix changes nothing at the game's normal tile size, so the draw-trace tests keep running there; canvas snapshots cover the sizes that differ. Moves, clicks and the picture's size stay C's. Only clear problems are fixed this way; larger redesigns wait until every game is ported. Rejected: one graphics pass after all the ports (more even, but games look rough until then and each has to be revisited). Done for Netslide (lines, wires and barriers), Cube (the grid's lines and the solid's edges) Inertia (the grid's lines, stop circles and outlines), Range (the grid's lines and the outlines of errors), Filling (the grid's lines and the cursor's outline), Signpost (the grid's lines and the cursor's corners), Palisade (the cursor's lines) and Map (the borders and the outlines of the cursor and of errors), which get wider with the tile by the formula of C's Net; and for Net itself (wires and box outlines, amended 2026-12-26: above 48 pixels a tile they are wider than C's, at about an eighth of the tile) and Slant (above 48 pixels a tile, wider grid lines and circles, and lines a 13th of the tile wide; at every size, the ends of faded lines are faded too), Bridges (the crosses, a 24th of the tile wide above 48 pixels), Dominosa (above 48 pixels a tile, wider lines between squares and cursor corners), Tents (at every size, no grid lines across the warnings; above 48 pixels a tile, wider grid lines, and outlines of the cursor and of warnings a 32nd of the tile wide), Magnets (at every size, crosses as thick as the signs), Rectangles (from 32 pixels a tile, lines about an eighth of the tile wide; above 48, wider grid lines), Galaxies (at every size, arrows and the cursor's outline as wide as the player's lines; above 48 pixels a tile, wider grid lines and dot outlines), Light Up (above 48 pixels a tile, wider grid lines, and wider outlines of lights and of the cursor), Pattern (above 48 pixels a tile, wider grid lines and cursor outline), Tracks (at every size, the cursor's outline above the track; above 48 pixels a tile, a wider one), Undead (above 64 pixels a tile, wider grid lines and outlines of monsters), Untangle (above 64 pixels a tile, points, numbers and lines grow with the tile, and so does how close a click has to be), Towers (above 48 pixels a tile, wider lines), Unequal (above 32 pixels a tile, wider signs and outlines), Keen (from 64 pixels a tile, wider lines between squares, digits clear of the clues, and pencil marks clear of the lines), Singles (from 48 pixels a tile, circles and cursor corners a 24th of the tile wide; above 48, wider grid lines) and Solo (from 64 pixels a tile, wider lines between squares and around cages, and numbers, sums and pencil marks clear of each other and of the lines) |
| — | Random seed for a game's UI | **Decided** 2026-12-26 | C's Net asks the front end for a random seed in `new_ui`, for its J key. Here the mid-end passes the seed it was made with to `Game::seed_ui`, which does nothing by default, after each `new_ui` of a new or loaded game. So a mid-end with a known seed always jumbles alike, which tests need, and games still never read the clock. The first jumble of every game in a session uses the same random numbers, which is accepted |
| — | Dark contrast and line widths | **Decided** 2026-12-28 | In every port, the Dark theme gives text, lines and symbols good contrast with each background they are drawn on, and where a line's width is open to choice, the thicker one is preferred. The contrast ratios in `crates/puzzles-theme/tests/lint.rs` (4.5 for text, 3 for the grid and errors) are the minimum. Classic keeps C's colours, and line widths still follow "Graphics fixes per game" (recipe steps 5 and 8 in §7) |
| — | Ties in Undead's sort | **Decided** 2026-12-29 | C's Undead sorts the maze's paths with the system's `qsort`, which leaves ties in another order on each system, so a seed gives different puzzles there. The port keeps ties in their order, as glibc does: a seed gives one puzzle on every system, the one of C on Linux. Seeds from C on macOS or Windows can give another puzzle; full game IDs and save files aren't affected. The oracle builds C with such a sort. Rejected: copying the sort of macOS (as uniform, but it ties the port to one vendor's code) |
| — | Untangle's circle | **Decided** 2026-12-29 | Untangle's points start in a circle made with the system's `sin` and `cos`, as in C. macOS rounds one cosine differently from Linux and Windows, so on some boards of 48 points and more, none of them presets, one point starts a 64th of a square lower there. The port matches C on each system. A test pins both circles. Rejected: the `libm` crate, which gives the circles of Linux and Windows everywhere, but not those of C on macOS |

---

## 1. Goals and non-goals

**Goals**
* Port the engine (core algorithms + mid-end) and all 40 official puzzles.
* **Cross-platform: Linux, macOS and Windows are all first-class.** Every
  platform gets CI, and there is no platform-specific code outside a few
  thin, `cfg`-gated spots.
* **A new, modern desktop front end.** It deliberately does *not* mimic the
  original front ends. It should offer what users expect today: themes
  (light, dark, follow-system, accessible palettes), fluid resizing and
  HiDPI, full-screen and immersive modes, a game library, session restore,
  and so on. See §4.
* Keep the C project's **engine-level** behaviour: game IDs, random
  seeds, move strings, save files and preference files. (The UI is free
  to change; the puzzles are not.)
* Use idiomatic, safe Rust (`#![forbid(unsafe_code)]` outside FFI test code).

**After release 1 (planned, Phase 9)**
* Printing: port `printing.c`/`ps.c` to `.ps`, plus PDF output (24 games support printing).
* A web/wasm build of the desktop app (eframe), replacing the C
  Emscripten/JS front end.

**Non-goals (out of scope)**
* Porting the original platform front ends (`windows.c`, `gtk.c`, `osx.m`,
  `emcc.c`, `nestedvm.c`, KaiOS) or reproducing their look and feel.
* `unfinished/` puzzles.
* Puzzle editors (`galaxieseditor`, `grapheditor`) and picture generators
  (`galaxiespicture`, `patternpicture`). The `#ifdef EDITOR` /
  `STANDALONE_PICTURE_GENERATOR` code paths are not ported.
* `mineobfusc` and `pearlbench` stand-alone tools (`puzzles-cli` covers
  benchmarking).
* Halibut docs toolchain and the icon generation pipeline. Icons and
  thumbnails are rendered by our own engine instead (§4), and rules text is
  converted once to Markdown (Phase 7).
* Native OS print dialogs (printing produces files).

### [DECISION 1] Compatibility with the C version: two levels (**decided**)

**Level 1: permanent, never broken.** Everything a user can exchange
with, or carry over from, the C version:
* `params#seed` produces the same description (and aux), and game IDs
  are accepted the same way;
* solver output and `text_format`;
* the text form of moves, save files and preference files: C files load,
  replay and re-serialise **byte-identically**.

This makes the C code a test oracle: every generator, solver and
codec can be checked mechanically, which is the main thing that keeps
a 95k-line port honest. Consequence: generators and solvers are ported
**faithfully** (same algorithm, same iteration order, same PRNG calls).
We modernise data ownership and error handling, not algorithms.
Idiomatic refactors happen behind the differential tests.

**Level 2: a porting gate, then free.** The sequence of draw calls
(with palette indices) that `redraw` emits must match C **until the
game is accepted as ported**. That proves the drawing code was
transliterated correctly. Afterwards the draw-trace oracle test for
that game is retired and becomes an ordinary snapshot, so we can then
improve the puzzle's graphics (anti-aliasing, nicer shapes, animation)
by deliberately updating snapshots.

Everything above the engine (window, layout, theme colours, menus,
chrome animations) is the new front end's and was never constrained.

Rejected alternatives: *fully exact forever* (blocks graphics
improvements); *equivalent but not exact* (no oracle, and existing game
IDs and saves break).

---

## 2. Repository / workspace layout

### [DECISION 2] Turn the root into a virtual workspace (**decided**)
The original root package (hello world) becomes a virtual workspace.
`src/main.rs` is removed.

```
puzzles-rs/
├─ Cargo.toml                  # [workspace], shared lints, profiles, deps
├─ rust-toolchain.toml         # pin stable (1.100) + clippy, rustfmt
├─ docs/
├─ crates/
│  ├─ puzzles-core/            # lib: everything platform-independent except the games
│  │  └─ src/
│  │     ├─ lib.rs
│  │     ├─ random.rs          # PRNG on top of sha1_smol (bit-exact with C)
│  │     ├─ misc.rs            # obfuscation, lenient hex, n_times_root_k, env_bool
│  │     ├─ dsf.rs, todo_queue.rs (tdq.c), divvy.rs,   # ported (D5 exception)
│  │     ├─ findloop.rs,                               # ported (D5 exception)
│  │     ├─ matching.rs, laydomino.rs, latin.rs        # ported (D5 exception)
│  │     ├─ sort.rs            # arraysort's heapsort (ported: tie order)
│  │     ├─ sorted_set.rs      # tree234 → sorted-vec SortedSet + find_rel
│  │     ├─ solver_log.rs      # SolverLog (C's solver_show_working)
│  │     │                     # combi → itertools (no wrapper)
│  │     ├─ grid.rs, grid/     # types; builder, periodic tilings, Penrose, hat, spectre, tables
│  │     ├─ loopgen.rs
│  │     ├─ game.rs            # `Game` trait, Button, MoveResult, ConfigItem, PresetMenu
│  │     ├─ palette.rs         # Role, Series, ColourSpec, `palette!` macro (no RGB)
│  │     ├─ drawing.rs         # `DrawingApi` trait + `Drawing` helper wrapper
│  │     ├─ midend/            # Midend<G>, undo chain, serialise, prefs, game-id parsing
│  │     ├─ printing.rs, ps.rs
│  │     └─ erased.rs          # object-safe `dyn Puzzle` wrapper for front ends
│  ├─ puzzles-theme/           # lib: Theme model, TOML loading, resolver, OKLab adaptation,
│  │                           #   built-in themes (themes/*.toml, incl. generated classic.toml)
│  ├─ puzzles-games/           # lib: one module per puzzle + registry `GAMES`
│  │  └─ src/{blackbox.rs, bridges.rs, ..., untangle.rs, lib.rs}
│  ├─ puzzles-canvas/          # lib: tiny-skia `DrawingApi` impl, text, blitters, DPR, PNG
│  │                           #   (no egui; used by desktop, CLI `render`, snapshot tests)
│  ├─ puzzles-desktop/         # bin `puzzles`: GUI front end (all games in one exe)
│  │  └─ src/
│  │     ├─ app/               # UI-toolkit-agnostic app state: session, settings,
│  │     │                     #   theme resolution, layout/zoom maths, persistence
│  │     └─ ui/                # egui: library, toolbar, overlays, dialogs, settings
│  ├─ puzzles-cli/             # bin `puzzles-cli`: generate / solve / render / grade / test-solve /
│  │                           #   benchmark / roundtrip (replaces *solver.exe, fuzzpuzz, benchmark.sh)
│  └─ c-oracle/                # publish=false, test-only: builds third_party/puzzles-c via `cc`,
│                              #   exposes them over FFI for differential tests
├─ third_party/
│  └─ puzzles-c/               # git submodule: upstream puzzles.git pinned to 616da16
├─ assets/fonts/               # Inter, JetBrains Mono (+ OFL licence texts)
└─ tests/corpus/               # copied icons/*.sav + generated golden data
```

### [DECISION 3] Granularity of the games crate (**decided**)
**One `puzzles-games` crate, one module per game, a cargo
feature per game (all on by default).** It's simple, and the registry is
a single `static GAMES: &[GameEntry]` instead of the generated
`generated-games.h`.

Alternative: one crate per game (40 crates). That gives better parallel
compilation and enforces isolation, but means more `Cargo.toml`
boilerplate. We can split later if compile times hurt. The module
boundary already gives most of the isolation.

---

## 3. Core design

### 3.1 The `Game` trait (replaces `struct game`)
Static dispatch inside each game and inside `Midend<G>`. Dynamic dispatch
only at the front-end boundary, where heterogeneous games are needed
(per rust-best-practices ch. 6: "box at the boundary").

```rust
// puzzles-core/src/game.rs (abridged; methods with a body are optional)
pub trait Game: 'static {
    type Params: Clone + PartialEq + fmt::Debug + Send + 'static;  // generated on a worker thread
    type State: Clone;            // shared immutable parts inside as Rc<…>
    type Ui;
    type DrawState;
    type Move: Clone + PartialEq + fmt::Debug;   // D4: typed moves

    const NAME: &'static str;
    const PREFERRED_TILESIZE: i32;
    const PALETTE: &'static [PaletteEntry];  // §4.2 / D7: named colour specs, no RGB
    const FLAGS: GameFlags = GameFlags::empty();  // SOLVE_ANIMATES, REQUIRE_RBUTTON, BUTTON_BEATS, ...
    const CAN_CONFIGURE: bool = false;     // also CAN_SOLVE, CAN_FORMAT_AS_TEXT_EVER,
    // ...                                 //   WANTS_STATUSBAR, IS_TIMED

    // params
    fn default_params() -> Self::Params;
    fn presets() -> PresetMenu<Self::Params> { PresetMenu::new() }
    fn decode_params(params: &mut Self::Params, s: &str);
    fn encode_params(params: &Self::Params, full: bool) -> String;
    fn configure(p: &Self::Params) -> Option<Vec<ConfigItem>> { None }
    fn custom_params(cfg: &[ConfigItem]) -> Result<Self::Params, GameError> { Err(GameError::unsupported()) }
    fn validate_params(p: &Self::Params, full: bool) -> Result<(), GameError>;

    // generation & state
    fn new_desc(p: &Self::Params, rng: &mut RandomState, interactive: bool) -> NewDesc;  // desc + aux
    fn validate_desc(p: &Self::Params, desc: &str) -> Result<(), GameError>;
    fn new_game(ctx: &mut GameCtx, p: &Self::Params, desc: &str) -> Self::State;
    fn set_public_desc(s: &mut Self::State, public_desc: &str) {}            // Mines
    fn solve(orig: &Self::State, cur: &Self::State, aux: Option<&str>)
        -> Result<Self::Move, GameError> { Err(GameError::unsupported()) }
    fn can_format_as_text_now(p: &Self::Params) -> bool { Self::CAN_FORMAT_AS_TEXT_EVER }
    fn text_format(s: &Self::State) -> Option<String> { None }
    fn status(s: &Self::State) -> GameStatus;   // Ongoing | Won | Lost
    fn timing_state(s: &Self::State, ui: &mut Self::Ui) -> bool { true }

    // UI and moves
    fn new_ui(s: Option<&Self::State>) -> Self::Ui;   // None: a prefs-only UI (C's new_ui(NULL))
    fn prefs(ui: &Self::Ui) -> Vec<ConfigItem> { .. }   // also set_prefs, encode_ui, decode_ui,
    // ...                                             //   request_keys, changed_state, current_key_label
    fn interpret_move(s: &Self::State, ui: &mut Self::Ui, ds: &Self::DrawState,
                      x: i32, y: i32, button: Button) -> MoveResult<Self::Move>;
    fn execute_move(ctx: &mut GameCtx, s: &Self::State, mv: &Self::Move) -> Option<Self::State>;
    fn encode_move(mv: &Self::Move, out: &mut String);                     // D4
    fn decode_move(s: &Self::State, text: &str) -> Result<Self::Move, MoveParseError>;  // D4, untrusted

    // drawing (draw state built without a drawing: mid-end drawing decision)
    fn compute_size(p: &Self::Params, tilesize: i32, ui: &Self::Ui) -> (i32, i32);
    fn new_drawstate(s: &Self::State) -> Self::DrawState;
    fn set_size(ds: &mut Self::DrawState, p: &Self::Params, tilesize: i32);
    fn redraw(dr: &mut Drawing<'_>, ds: &mut Self::DrawState, old: Option<&Self::State>,
              new: &Self::State, dir: i32, ui: &Self::Ui, anim_time: f32, flash_time: f32);
    fn anim_length(old: &Self::State, new: &Self::State, dir: i32, ui: &mut Self::Ui) -> f32 { 0.0 }
    fn flash_length(old: &Self::State, new: &Self::State, dir: i32, ui: &mut Self::Ui) -> f32 { 0.0 }
    fn cursor_location(ui: &Self::Ui, ds: &Self::DrawState, s: &Self::State,
                       p: &Self::Params) -> Option<Rect> { None }
}

pub enum MoveResult<M> { Unused, NoEffect, UiUpdate, Move(M) }
```

Notes:
* `can_solve`, `can_configure`, and so on become `bool` consts defaulting
  to false (`const CAN_SOLVE: bool`); C's `flags` int is `const FLAGS:
  GameFlags`. The conformance test (`puzzles-games/tests/conformance.rs`)
  checks each const against its method for every game.
* `GameCtx` gives `new_game`/`execute_move` the narrow mid-end callback
  that Mines needs (`supersede_game_desc`) without a back-pointer: it
  collects the request, and the mid-end applies it after the call.
* `free_*` / `dup_*` disappear (`Drop` / `Clone`). `fetch_preset` and
  `preset_menu` become `presets()`.
* `decode_move` returns the unit `MoveParseError` where C's
  `execute_move` returns NULL for text it can't parse; like C, it gives
  no reason (decision log).
* Sentinels become `Option`: `current_key_label`'s `""` is `None`;
  `get_cursor_location` leaving its outputs unset is `None`.
* `redraw` keeps C's argument list, so ports stay easy to compare.
* Printing (`can_print`, `print_size`, `print`) joins the trait with
  printing in Phase 9, as default methods, so no game changes then.

### [DECISION 4] Move representation: typed moves (**decided**)
Each game defines `type Move`. `interpret_move` produces it, `execute_move`
consumes it, `solve` returns it, and the mid-end's undo chain stores it.
Text exists only at the persistence edge (save files) through the
game's codec.

**What the C formats look like (survey):**
* mostly a letter + comma-separated integers: `R7,1,1` (solo),
  `A3,4` (net), `F2,5` (mines);
* **compound moves** joined by `;` in 15 games (bridges, dominosa,
  galaxies, lightup, magnets, map, mines, net, pearl, singles, slant,
  tents, tracks, undead, untangle);
* `solve` output almost always starts with `S` (`S`, `S;…`, or `S` + a
  whole-grid payload).

**Design consequences:**
* Decoding **needs context**, so it isn't a plain `FromStr`: Solo's `S`
  payload is validated against the grid size, and Mines coordinates depend
  on the grid type. Hence `decode_move(&State, &str)`. Encoding is
  context-free.
* Typical shape:
  ```rust
  // net.rs (illustrative; the exact variants come from net.c's execute_move)
  pub enum NetMove {
      Ops { jumble: bool, ops: Vec<NetOp> },   // "J;…" / plain "A3,4;C1,2;…"
      Solve(Vec<NetOp>),                        // "S;…"
  }
  pub enum NetOp { RotA(i32, i32), RotC(i32, i32), Flip(i32, i32), Lock(i32, i32), … }
  ```
* `decode_move` only does **syntax and range** checks. Legality against
  the current state stays in `execute_move`, which still returns `None`
  for an illegal move, as in C.
* **Canonical encoding:** `encode_move(decode_move(s)) == s` byte-for-byte
  for every string the C encoders produce. C's `sscanf` is lenient (leading
  spaces, `+` signs). We accept at least everything C *emits*, and record
  any deliberate strictness differences per game.
* The type-erased `dyn Puzzle` layer and save/load work in text; inside
  the engine everything is typed.
* Bonus for the new front end: a typed move can later carry an optional
  `describe_move()` (for example "Place 5 at C4") for a readable move
  history, screen-reader announcements and replay.

Cost accepted: every game gets a `Move` enum and a hand-written codec,
which is more upfront work than keeping strings. The tests in §6
(codec round-trip, C corpus, differential fuzz) keep it safe.

Rejected: strings at the trait boundary with private parsing (less type
safety, and the engine can't reason about moves).

### 3.2 Drawing
```rust
pub trait DrawingApi {
    fn draw_text(&mut self, x: i32, y: i32, font: FontType, size: i32, align: Align, colour: ColourIdx, text: &str);
    fn draw_rect(...); fn draw_line(...); fn draw_polygon(&mut self, pts: &[Point], fill: Option<ColourIdx>, outline: ColourIdx);
    fn draw_circle(...); fn draw_thick_line(...);
    fn draw_update(&mut self, x: i32, y: i32, w: i32, h: i32);
    fn clip(...); fn unclip(&mut self);
    fn start_draw(&mut self); fn end_draw(&mut self);
    fn status_bar(&mut self, text: &str) {}
    fn blitter_save(&mut self, bl: &Blitter, x: i32, y: i32);   // allocates on first use
    fn blitter_load(&mut self, bl: &Blitter, x: i32, y: i32);
    // print hooks with no-op defaults
}
```
Blitters are plain handles (`Blitter { id, w, h }`) that games create
without a drawing (mid-end drawing decision): the draw state can then be
built in `new_game`/`size` while drawing itself is deferred to
`Midend::redraw`.
Games receive `&mut Drawing<'_>`. This wrapper holds `&mut dyn DrawingApi`
plus the helpers from `drawing.c`/`misc.c` (`draw_rect_outline`,
`draw_text_outline`, `draw_rect_corners`, status-bar rewriting). Using
`dyn` here is deliberate: it keeps each game monomorphic, and one vtable
call per primitive is negligible.

Implementations:
* `NullDrawing` (tests, `roundtrip`),
* `RecordingDrawing` (logs every call, used for **draw-trace differential tests**),
* the GUI canvas (desktop),
* `PsDrawing` (PostScript printing).

### 3.3 Other core mappings
| C | Rust |
|---|---|
| `random_state` | `RandomState` (bit-exact counter generator on `sha1_smol`; `random_upto` keeps the same rejection loop; deliberately not a `rand_core::RngCore`) |
| `combi_ctx` | `itertools::Itertools::combinations` (same lexicographic order; oracle-checked) |
| `bin2hex`/`hex2bin` | `hex` crate |
| `DSF*` | three types `Dsf`, `MinDsf`, `FlipDsf` sharing the `DisjointSets` trait (`find`, `set_size`, `same_set`, `reset`); `union` per type (`FlipDsf::union` takes the flip); `dsf_copy`/`dsf_free` → `Clone`/`Drop` |
| `tdq` | `TodoQueue` (`todo_queue` module): `VecDeque` + membership flags; `tdq_remove`'s `-1` → `pop() -> Option<usize>`, so loops become `while let Some(k) = todo.pop()` |
| `shuffle(void *, n, eltsize, rs)` | `RandomState::shuffle<T>(&mut [T])`: generic instead of `void *` + size; same draws as C |
| `obfuscate_bitmap(bmp, bits, decode)` | `misc::obfuscate_bitmap` / `misc::deobfuscate_bitmap`: two functions instead of a flag |
| `bin2hex` / `hex2bin` | `misc::bytes_to_hex` (`hex` crate) / `misc::hex_to_bytes` (ported: C's leniency is observable in game IDs; `None` where C asserts) |
| `getenv_bool(name, dflt)` | `misc::env_bool(name) -> Option<bool>`; callers `unwrap_or` their default (C's `-1` "no preference" is `None`) |
| rest of `misc.c` | `move_cursor` → `misc::move_cursor` (returns `MoveResult`); `button2label` → `Button::label` (`None` where C calls `fatal`); `draw_rect_outline`/`draw_rect_corners`/`draw_text_outline` → `Drawing` methods; `game_mkhighlight`/`colour_mix` → theme roles and `DeriveOp::Highlight`/`Lowlight`/`Mix` (D7); `c2pos`/`c2diff`/`pos2c` → `misc::border_position`/`border_step`/`border_square` (used only by Netslide); `free_cfg`/`free_keys` → `Drop`; `fgetline`/`make_prefs_path`/`copy_left_justified` → mid-end and front end; `swap_regions`/`compare_integers` → `slice::swap`/`Ord::cmp` |
| `tree234` | `BTreeSet`/`BTreeMap` where only add/del/find/count are used; `sorted_set::SortedSet` (the `sorted-vec` crate) where positional ops are used: `add234` → `find_or_insert` (keeps an equal element already present, as C does), `index234` → indexing, `delpos234` → `remove_index`, `findrel234`/`findrelpos234` → `sorted_set::find_rel` (exact as long as at most one element compares equal to the key, which holds for every C caller). No tree234 port |
| `arraysort` (`sort.c`) | `sort::heap_sort_by(&mut [T], cmp)`: C's heapsort ported, because Dominosa's comparators tie and heapsort orders ties its own way; `slice::sort_by` only where a comparator can't tie |
| `grid` pointers | arena `grid::Grid` with `faces()`, `edges()` and `dots()`, connected by `FaceId(u32)`, `EdgeId` and `DotId`, which index the grid (`grid[id]`); NULL for the outside → `Option<FaceId>`. A grid never changes, so games share one through `Arc` instead of C's reference count, and `incentre(face)` returns its result instead of storing it in the face |
| `grid_type` and the functions that take one | `grid::Tiling`: `validate_size`, `size` (`grid_compute_size`), `new_desc`, `validate_desc`; `Grid::new(tiling, w, h, desc)` returns an error where C asserts |
| `generate_loop` | `loopgen::generate_loop(&Grid, &mut RandomState, Option<&mut Bias>) -> Vec<Colour>`; the bias function is a closure instead of a pointer and a `void *ctx` |
| `findloop` | `LoopFinder` (reusable buffers): `run(n, \|v\| neighbours_of(v))` with a closure returning an iterator instead of the `void *ctx` first/next callback; `has_loop()`, `is_loop_edge(u, v)` (C's "non-edge counts as loop edge" quirk kept), `is_bridge(u, v) -> Option<(usize, usize)>` instead of a bool + two out-parameters |
| `matching` | `Matcher` (reusable buffers, replacing C's scratch space): `run(nl, nr, \|l\| neighbours_of(l), rng: Option<&mut RandomState>) -> usize` with a closure instead of `int **adjlists` + `adjsizes`; `left_to_right()`/`right_to_left()` return `&[Option<usize>]` instead of `-1`-filled out-arrays; `witness() -> (Vec<bool>, Vec<bool>)`. The randomised search permutes the matcher's own copy of the lists, not the caller's (no caller reuses them); same draws as C |
| `divvy_rectangle` / `divvy_rectangle_attempt` | `divvy::divvy_rectangle(w, h, k, &mut RandomState) -> Dsf` and `divvy::try_divvy_rectangle(..) -> Option<Dsf>` (`None` where C returns NULL); the result is a `Dsf` built with C's unions, so representatives match C too (Solo numbers jigsaw blocks by them); C's `-1`/`-3`/`-2` markers become `Owner`/`Visit` enums; an empty rectangle gives an empty `Dsf` where C asserts |
| `domino_layout` / `domino_layout_prealloc` | `laydomino::domino_layout(w, h, &mut RandomState) -> Vec<usize>` (partner square per square, itself for an odd area's leftover); one function, since `_prealloc`'s caller-supplied buffers are only an allocation detail; an empty grid gives an empty layout where C asserts |
| `latin.c` solver | `latin::LatinSolver` (owns its grid; `new` = `latin_solver_alloc`, `solve` = `latin_solver_main`, `into_grid` writes back); games implement `LatinRules` (see the decision log); `Deduction`/`Outcome` enums; `Levels` struct for the `diff_*` arguments; scratch space is per call. Strategies stay `pub` (`elim`, `set`, `forcing`, `diff_simple`, `diff_set`) with C's raw cube offsets, since game deductions use them |
| `latin_generate` / `_rect` / `latin_check` | `latin::generate` / `generate_rect` (on `Matcher`, same draws); `latin_check` → `has_latin_counts` (true = is Latin, the negation; like C it checks symbol counts only) |
| `solver_show_working` / `solver_recurse_depth` globals | `solver_log::SolverLog` (verbosity, depth, collected text), carried by each solver (`LatinSolver::log`) |
| `config_item` union | `enum ConfigValue { String(String), Choices { names: Vec<&'static str>, selected: usize }, Bool(bool) }` |
| `preset_menu` tree | `PresetMenu<P> { entries: Vec<PresetEntry<P>> }` with `enum PresetEntry { Preset{title, params, id}, Submenu{title, menu, id} }` |
| `midend` | `midend::Midend<G>` (undo chain, generation, game IDs, animation and timer, sizing, presets, config dialogs, prefs, save files); `erased::Puzzle` is the object-safe face front ends hold as `Box<dyn Puzzle>`; `puzzles_games::GAMES`/`find(name)` is the registry |
| `midend_state_entry` (`state`, `movestr`, `movetype`) | `Entry { state, step: Step }` with `Step::{NewGame, Move(M), Solve(M), Restart(desc)}`: typed moves (D4) |
| `PKR_*`, `CFG_*` | `KeyResult` (ordered like C's codes, so combining keeps the smaller), `ConfigKind`; dialogs are `Config { title, items }` |
| `midend_serialise(write cb)` | `fn serialise(&self, w: &mut impl io::Write) -> io::Result<()>` |
| `midend_deserialise(read cb)` | `fn deserialise(&mut self, r: &mut impl io::Read) -> Result<(), DeserialiseError>` (`Invalid(C's message)` or `Io`); `identify_game(r)` |
| `midend_load_prefs` / `midend_save_prefs`, `be_prefs` | `load_prefs` / `save_prefs` (C's file format); the saved preferences are kept as `ConfigItem`s, not serialised text |
| newgame undo/redo buffers | a typed `Snapshot` of the old game (mid-end decision (c)) |
| `<GAME>_DEFAULT`, `<GAME>_PRESETS`, `<GAME>_TILESIZE` getenv | `MidendOptions` (`from_lookup(name, lookup)` applies C's names and parsing; extra presets are a structured list, also filled from the user's `presets.toml`, see the "User presets" decision); `STYLUS_BASED` is `MidendOptions::stylus_based` |
| `activate_timer`/`deactivate_timer`, `midend_redraw` calls, id-change callback | `wants_timer()`, `is_dirty()` + `redraw(&mut dyn DrawingApi)`, `take_id_changed()` |
| `printf("%g")`, `atof` (the save file's `TIME`) | `parse::format_g`, `parse::atof` |
| `fuzzpuzz` | `puzzles-cli roundtrip` (`puzzles_cli::roundtrip`) |
| GTK batch mode (`--generate N ID`) | `puzzles-cli generate <game> [ID] [-n N]` (CLI decision (a): no seed numbering, timing or save options) |
| `game_colours()` | `const PALETTE: &[PaletteEntry]` (`palette!`: entry name + `ColourSpec`), resolved by `puzzles_theme::ThemeSet::resolve`; C's values live in the generated `themes/classic.toml` |
| `frontend_default_colour` | Classic's `background`, 0.9 grey (Classic decision (a)); the oracle's shim returns the same |
| `game_mkhighlight` / `game_mkhighlight_specific`, `colour_mix` | `puzzles_theme::bevel` (base, highlight, lowlight; bit-exact) and `mix`; `DeriveOp::Highlight`/`Lowlight`/`Mix` |
| button ints + `MOD_*` | `struct Button { kind: ButtonKind, mods: Modifiers }` (bitflags) with `From<i32>`/`Into<i32>` for the save-file/UI-string paths |
| `#ifdef STANDALONE_SOLVER` | solvers live in the game module as `pub` fns; `puzzles-cli` calls them; verbosity is a `SolverLog` parameter, not a global |
| `atoi`, `sscanf("%d")`, `isdigit` loops on game IDs and moves | `parse::atoi`, `parse::scan_int`, `parse::skip_digits` on bytes: C's leniency (spaces, signs, trailing text); out-of-range numbers truncate a 64-bit `long`, as C on Linux and macOS (Windows C saturates at `i32`; both agree on every number that fits) |
| `debug(())` | `log::debug!` (gated, zero-cost when disabled) |

### 3.4 Errors (rust-best-practices ch. 4)
* `puzzles-core`: `thiserror` enums per area (`DeserialiseError`,
  `GameIdError`, `ConfigError`).
* Game validation: `GameError(Cow<'static, str>)` carrying the **same
  user-facing messages as C** (useful in differential tests and for users).
* Untrusted input (game IDs, descriptions, move strings, save files) must
  **never panic**. It returns `Err`/`None`. The fuzz round-trip enforces this.
* Internal invariants: `assert!` stays on in release, matching the C
  project's deliberate policy. No `unwrap()` on user-input paths.
* Binaries (`puzzles-cli`, `puzzles-desktop`) may use `anyhow`.

### 3.5 Numeric conventions
* Coordinates and game arithmetic stay `i32`, as in C (negative offsets
  and `-1` sentinels are everywhere). Index with `usize` via small helpers
  (`idx(x, y, w)`), so conversions happen in one place.
* `f32` vs `f64` follow the C types exactly in generators
  (rect.c, undead.c) and in drawing.
* **No fused multiply-add on either side.** Rust never contracts
  `a * b + c` into an FMA implicitly. C compilers may: clang defaults to
  `-ffp-contract=on`, which fuses on Apple Silicon/ARM, and GCC in GNU mode
  defaults to `fast`. That would change the last bit of some float results,
  so the C oracle would disagree with Rust on ARM machines only. Rule: the
  oracle build always passes `-ffp-contract=off` for clang/gcc, and keeps
  MSVC at `/fp:precise` without `/fp:contract`. In Rust, ported code
  never uses `mul_add` (the C code never calls `fma()`).
* Every `qsort` call site is checked for comparator ties. Where ties are
  possible, we reproduce the tie-break explicitly and add an oracle test.

---

## 4. Front end design (new, not a port)

The front end is a new application built on the engine. The engine
API (`Midend<G>` behind `dyn Puzzle`) is the only contract. The mid-end
never calls the front end: each frame the front end feeds it events,
reads `wants_timer()`, `is_dirty()` and the game-ID-changed flag, and
calls `redraw(&mut canvas)` when dirty (decision log). It already
supports everything below: arbitrary window sizes, device pixel ratio,
cursor location reporting (for keyboard/accessibility), serialisation
(for session restore), and preferences.

Testability rule: logic that doesn't need egui lives in `app/` and has
unit tests. This covers layout and zoom maths, theme resolution, session
persistence, and input mapping. `ui/` stays thin.

### 4.1 Window, resizing and HiDPI
* **Fluid resize:** on every size change we compute the largest tile size
  that fits the canvas area **in physical pixels** (C's `midend_size`
  logic with `device_pixel_ratio` = egui `pixels_per_point`), rebuild the
  pixmap and do a full redraw. The image is always crisp, never a scaled
  texture. A full redraw of a puzzle is a few milliseconds on the CPU, so
  live-resize can re-render every frame. If that ever proves too slow,
  throttle it and show the scaled old texture in between.
* **Aspect handling:** the puzzle is centred, and the surrounding area is
  filled with the theme's background so letterboxing is invisible.
* **Zoom:** "fit to window" by default, plus Ctrl/Cmd `+`/`-`/`0` and
  Ctrl+wheel for manual zoom with scrolling/panning when larger than the
  window (details in the full-screen, immersive and zoom decision).
* **Per-monitor DPI changes** (dragging between screens) trigger a re-layout.
* Window size, position, maximised and full-screen state are remembered
  per game.

### 4.2 Themes
Problem found in the C code: palettes are built from
`frontend_default_colour()` (the background), colours derived from it
(`game_mkhighlight` in 22 games, `border = 0.5 × background`), and
**hard-coded RGB** (for example Net's "wires are black", "powered is cyan").
Changing only the background works for light tints but breaks dark mode
(black wires on a dark grey, borders darker than the background).

### [DECISION 7] Theme architecture: no RGB in back ends (**decided**)
**Principle: back ends never contain colour values.** A game *declares*
its palette as a list of named, semantic colour specs. A **theme** (pure
data) supplies every RGB value. The C `game_colours(frontend*)` function
disappears from the `Game` trait.

#### 7a. What the C palettes contain (survey of all 40 games)
| Kind | Examples | Share |
|---|---|---|
| Shared UI roles | BACKGROUND, HIGHLIGHT/LOWLIGHT (`game_mkhighlight`, 22 games), GRID, TEXT/INK/FOREGROUND, CURSOR, ERROR, FLASH | nearly every game |
| Shared puzzle roles | CLUE (given), USER (entered), PENCIL (notes), DONE/CORRECT/SATISFIED, HINT, SELECTED, FAINT/UNKNOWN, shaded cells (pattern FULL, lightup/range/singles BLACK, mosaic MARKED) | ~25 games |
| Categorical series | flood 1–10, guess 1–10, samegame 1–9, map 0–3, mines numbers 1–12, unruly 0/1 (+ hi/lo), signpost chain hues | 7 games |
| Derived from another colour | net BORDER = 0.5 × bg, LOCKED = 0.75 × bg; unruly 0_HIGHLIGHT | many |
| Truly game-specific | net POWERED/BARRIER/ENDPOINT, tents GRASS/TREELEAF, undead GHOST/VAMPIRE/ZOMBIE, inertia GEM/MINE, mines FLAG/BANG | ~20 games, a few each |

#### 7b. Types (in `puzzles-core::palette`, no dependencies)
```rust
/// Semantic roles shared by all games; the theme defines each one.
pub enum Role {
    Background,
    Highlight, Lowlight,   // 3D bevel light/shadow. Theme roles, not computed from
                           // Background as in C, so flat themes can drop bevels
                           // (set both close to Background); Classic keeps C's values.
    Ink, Grid, Cursor, Error, Flash,
    Clue, UserEntry, Pencil, Done, Hint, Selected, Faint,
    Filled,                // a shaded/"black" cell: pattern FULL, lightup/range/
                           // singles BLACK, mosaic MARKED. Real black/white *pieces*
                           // (pearl pearls, galaxies dots) stay `Specific`.
}

/// Named categorical series (distinguishable colours, colour-blind aware).
pub enum Series { Pieces, Numbers, Binary, Chains }

pub enum ColourSpec {
    Role(Role),
    Series(Series, u8),                         // n-th colour of a series
    Derived { base: ColourRef, op: DeriveOp },  // relational, not RGB: Shade(0.5), Mix(other, t), Lighten(..)
    Specific(&'static str),                     // game-scoped key, e.g. "powered"
}
```
Each game declares its palette with a small macro that generates
the colour-index enum *and* the static spec table:
```rust
palette! { // net.rs
    Background => Role(Background),
    Wire       => Role(Ink),
    Powered    => Specific("powered"),
    Barrier    => Specific("barrier"),
    Err        => Role(Error),
    Endpoint   => Specific("endpoint"),
    Border     => Derived { base: Background, op: Shade(0.5) },
    Locked     => Derived { base: Background, op: Shade(0.75) },
}
// → enum Col { Background = 0, Wire, … }  +  const PALETTE: &[ColourSpec]
```
`Game` gets `const PALETTE: &'static [ColourSpec]` in place of `colours()`.
Draw calls still use palette **indices** (the enum), so the engine and
the draw-trace parity tests are unaffected.

#### 7c. Themes are data (`puzzles-theme` crate)
* TOML files: roles, series, optional per-game sections for
  `Specific` keys (and overrides of any entry), and an optional `[ui]`
  section for the app chrome. Built-in themes are bundled with
  `include_str!`.
* **Authoring:** in the first release, user themes are TOML files in the
  config dir, **hot-reloaded** while the app runs (edit, save, see it
  instantly). An **in-app theme editor** (colour pickers, live preview of
  the current puzzle, "save as new theme", contrast warnings) comes in
  Phase 9 (after release 1). It writes the same TOML format.
  ```toml
  name = "Dark"
  extends = "classic"
  dark = true
  [roles]
  background = "#1e1f22"
  ink        = "#e3e3e3"
  error      = "#ff6b6b"
  filled     = "#d0d0d0"
  highlight  = "#2a2b2f"     # flat look: bevels close to background
  lowlight   = "#17181a"
  [series]
  pieces = ["#4e79a7", "#f28e2b", "#e15759", "#76b7b2", "#59a14f", "#edc948", "#b07aa1", "#ff9da7", "#9c755f", "#bab0ac"]
  [game.net]
  powered = "#22d3ee"
  [ui]                      # optional; anything omitted is derived from the roles
  accent  = "#7aa2f7"
  panel   = "#25262a"
  ```
* **One theme styles everything.** The egui `Visuals` (window and panel
  fills, text, widget states, selection, accent, hyperlinks) are built
  from the theme's `[ui]` section. Any key it leaves out is derived from
  the puzzle roles (`background` → window fill, `ink` → text, `selected`
  → selection, `cursor`/`accent` → focus rings). Choosing a theme
  re-skins the whole app consistently. Follow-system switches between a
  light and a dark theme that the user picks in settings.
* **Resolution** (pure function, unit-tested):
  `resolve(&[ColourSpec], game, &Theme) -> Vec<Rgb>`. Lookup order:
  per-game override → role/series/specific value in this theme → parent
  theme (`extends`). A game-specific key a dark theme doesn't define is
  **auto-adapted** from its parent's value: OKLab lightness is remapped
  relative to the two backgrounds, keeping hue and chroma. A new theme
  therefore only needs to define roles and series to be usable, and can
  refine individual games later.
* **"Classic"** is the complete base theme. It reproduces the C colours
  exactly, and it's **generated, not hand-typed**: the oracle dumps every
  C `game_colours()` output, and a script writes `classic.toml`. Role
  values come from the C defaults (Highlight/Lowlight from C's
  `game_mkhighlight` of the default background), and `Specific` keys come
  from each game. Wherever a game's C colour for a role differs from the
  Classic role value (for example one game's "ink" is a dark grey rather
  than black), the script emits a `[game.<name>]` override, so parity
  holds exactly.
* Shipped themes: Classic, Light, Dark, Follow-system (default),
  High-contrast, and colour-blind-safe variants (overriding `series` and
  the few hue-critical game keys).
* Theme switches are live: resolve the palette again, rebuild the egui
  `Visuals`, and force a full redraw.

#### 7d. Porting rule and tests
* Porting a game's `game_colours()` means classifying each entry as
  Role / Series / Derived / Specific. It's a small, reviewable table per game.
  A wrong classification can never change the Classic look, because of
  the test below.
* **Palette parity test:** for every game,
  `resolve(PALETTE, Classic)` must equal the C `game_colours()` output
  (oracle), within float epsilon.
* **Theme lint test:** every built-in theme defines every role and
  series; contrast checks (WCAG ratio) for Ink/Clue/UserEntry/Error
  against Background in each theme.
* Printing keeps its own monochrome/hatched mapping (the C `print()`
  functions use `print_mono_colour`, `print_grey_colour`, …), unaffected by themes.

Alternatives considered: (a) keep C's `colours()` functions with a theme
input and apply an automatic transform. Fewer upfront changes, but RGB
stays in 40 back ends and themes can't be authored as data. (b) Only
swap the background, which gives no real dark mode. (c) Post-process
filter on canvas pixels, which mangles meaning (red errors turn cyan).

### 4.3 Full-screen and immersive modes
* **Full-screen**: F11 on Windows/Linux, Ctrl+Cmd+F on macOS (native Spaces).
  Uses `ViewportCommand::Fullscreen`.
* **Focus/immersive mode**: hides all chrome. The puzzle is maximised; a
  translucent toolbar appears on mouse movement near the top edge or on
  Esc (when the game doesn't use it) and auto-hides. The status bar and
  timer become a subtle overlay. Independent of full screen (decision log).
* **Reduced motion** *(after release 1)*: respect the user setting by
  shortening or skipping animations and flashes (`anim_length`/`flash_length`
  scaled in the front end, not in the games).

### 4.4 Feature scope by release (**decided** 2026-11-25)
**Release 1** = all 40 puzzles ported, plus the foundation (§4.1–4.3)
and exactly **one** extra feature: the rules and controls side panel.
Everything else in this table comes after release 1.

| Feature | Release | Notes |
|---|---|---|
| **Toolbar + shortcuts** | 1 (foundation) | New, Restart, Undo, Redo, Solve, Zoom, Full-screen; standard shortcuts per OS (Cmd on macOS) |
| **Simple game list** | 1 (foundation) | plain list of the 40 games with name and one-line description |
| **Session restore** | 1 (foundation) | auto-save every game on exit or switch (midend serialise), resume on launch; no lost progress |
| **Settings** | 1 (foundation) | global settings (theme, UI scale) and per-game preferences (C `get_prefs`/`set_prefs`), in one dialog |
| **User presets** | 1 (foundation) | per-game presets from a hand-edited `presets.toml` (C parameter strings, submenus), hot-reloaded, listed after the built-ins |
| **Sharing** | 1 (foundation) | copy/paste game ID or seed, drag-and-drop `.sav` files onto the window, open `.sav` from the OS file manager |
| **Keyboard play** | 1 (foundation) | already provided by the back ends' cursor mode; the front end just maps keys (§4.5) |
| **Rules and controls side panel** | **1 (the one extra)** | per-game rules and controls, converted once from `puzzles.but` to Markdown, shown in a collapsible side panel next to the puzzle (hidden in immersive mode) |
| **Packaging** | 1 (needed to ship) | Windows (MSI/zip), macOS `.app`/`.dmg`, Linux (AppImage / Flatpak / `.deb`) via `cargo-packager`; signing/notarisation later |
| Game library upgrade | later | live-rendered thumbnails (our engine renders `icons/*.sav`), search, recently played |
| Statistics | later | completion times, games solved per preset, best times (stored locally) |
| Touch and pen | later | long-press = right click (for `REQUIRE_RBUTTON` games), pinch to zoom; uses the existing `STYLUS_SUPPORT` flag |
| Accessibility extras | later | high-contrast and colour-blind themes, reduced motion, screen-reader labels via AccessKit (built into egui), visible-focus polish |
| Localisation | later | translated UI. To keep this cheap later, release 1 keeps all UI strings in one module, with no translation framework yet |
| In-app theme editor | later | D7: colour pickers + live preview, writes theme TOML |
| Save as preset | later | "save current parameters as a preset" from the custom-params dialog, writing `presets.toml` with `toml_edit` (comments kept) |
| Command palette | later | optional |

### 4.5 Input mapping
Keyboard and mouse events map to the engine's `Button` (including
`CURSOR_*`, `MOD_*` and the numeric keypad flag). There's a small, tested
table per OS (Cmd vs Ctrl). Mouse-button priority flags
(`BUTTON_BEATS`) are honoured as in the C mid-end.

---

## 5. Dependencies

### [DECISION 5] Dependency policy (**decided**) and dependency set

**Policy.** Keeping dependencies to a minimum is *not* a goal. When an
established crate does the job, we use it rather than reimplementing.
A crate qualifies if it is actively maintained, widely used, has an
MIT/Apache-compatible licence, and builds on Windows, macOS and Linux
(and on wasm if it's used by shared code).

**The one exception comes from D1 level 1.** Code whose *output*
decides which puzzle a seed produces, or how a C save file replays,
must behave exactly like the C code. A crate may replace such code only
if its result is **uniquely determined by its input** (a SHA-1 digest,
the order of a sorted set, the sequence of k-combinations) *and* an
oracle test proves equality. Algorithms that return *one of several
valid answers* are ported, because a different library would pick a
different answer and change the puzzles. That covers union-find
representatives, bipartite matchings, Latin squares, polyomino division,
domino layouts, loop generation and grid generation.

**About `rand`.** The C generator is a custom SHA-1 counter scheme, and
`rand`'s generators and helpers (`gen_range`, `shuffle`) consume random
bits differently from C's `random_upto`/`shuffle`. Using them in a
generator would change every puzzle. So:
* `RandomState` (C-compatible) is ours. It deliberately does **not**
  implement `rand_core::RngCore`, so `rand` helpers can't be used in a
  generator by accident.
* `rand` **is** used outside the compatibility boundary: creating fresh
  seeds for new games (C's `get_random_seed`, done by the front end and
  CLI), test data, and front-end effects.

#### Engine (`puzzles-core`, `puzzles-games`)
| Crate | Replaces / provides | Compatibility note |
|---|---|---|
| `sha1_smol` (**decided**) | SHA-1 under the PRNG and `obfuscate_bitmap` | digest is unique; the PRNG logic on top (`random_bits`, `random_upto`) is ported; oracle-checked in Phase 0 |
| `itertools` | `combi.c` (`combinations`), plus general iterator helpers | same lexicographic order as C's `next_combi`; oracle-checked |
| `BTreeSet`/`BTreeMap` (std) + `sorted-vec` (**decided**) | `tree234.c`. Std collections where only add/del/find/count are used; `sorted-vec` for the files that need an element by its position (`index234`, `delpos234`), such as flip, latin, net, netslide and pegs. Loopgen, penrose and spectre use these functions only to go through all elements or to take the first, so they have std collections | a sorted set's order is unique for a given comparator; oracle-checked against `tree234.c`; loopgen takes as long as C with `BTreeSet`, on grids from 400 to 10,000 faces |
| `hex` | `bin2hex`/`hex2bin` | format is unique |
| `thiserror` | error enums | — |
| `bitflags` | `Modifiers`, `GameFlags` | — |
| `log` | the C `debug()` macro | — |
| *ported, not replaced* | random generator logic, `dsf`, `tdq`, `matching`, `latin`, `divvy`, `laydomino`, `loopgen`, `findloop`, `grid` + Penrose/Hat/Spectre, `sort` call sites with possible ties | output is either one of many valid answers (would change puzzles) or tightly bound to C semantics. `findloop` (bridge detection) has a unique answer, but **`petgraph` was evaluated and rejected** (2026-11-25): 0.8's `algo::bridges` returns only bridge edges (no per-side component sizes, which Dominosa needs), needs a graph built from the callback on every call (Dominosa's solver loop), and treats a repeated neighbour as a loop where C doesn't. Ported instead |

#### Themes (`puzzles-theme`)
| Crate | Provides |
|---|---|
| `serde` + `toml` | theme files |
| `palette` | colour types, sRGB↔OKLab/OKLCH conversions for dark-theme auto-adaptation, contrast maths (replaces the planned hand-written OKLab code) |
| `csscolorparser` (with `serde`) | theme authors can write any CSS colour syntax (`#1e1f22`, `rgb(…)`, `hsl(…)`, named colours) |
| `notify` (feature-gated) | hot-reload of user theme files and `presets.toml` |

#### Canvas (`puzzles-canvas`)
| Crate | Provides |
|---|---|
| `tiny-skia` (with `png`) | persistent puzzle canvas; PNG export for thumbnails, `puzzles-cli render` and snapshot tests |
| `ab_glyph` + bundled fonts | text in the canvas. **Inter** for `FONT_VARIABLE` and **JetBrains Mono** for `FONT_FIXED` (both OFL). The same two fonts are registered with egui for the app UI, so puzzles and app render identically on every OS. Noto Sans is added as a fallback with localisation |

#### Desktop (`puzzles-desktop`)
| Crate | Provides |
|---|---|
| `eframe` / `egui` | window, menus, dialogs, clipboard, IME, AccessKit, a path to wasm (D6) |
| `egui_extras` | images/SVG in the UI (icons; later, library thumbnails) |
| `egui_commonmark` (or similar) | renders the per-game Markdown rules in the side panel (release 1) |
| `egui-phosphor` | toolbar and menu icons (desktop shell decision; it pins eframe/egui to 0.36 for now) |
| `egui-file-dialog` | Save and Load dialogs drawn with egui (persistence decision; 0.15 is the release for egui 0.36) |
| `eframe` `persistence` | window size and place, and the file dialogs' folders, in `app.ron` |
| `directories` | per-OS config/data paths |
| `serde` + `toml` | app settings, statistics, user presets (puzzle prefs and saves keep the C formats) |
| *(later)* `toml_edit` | writing `presets.toml` from the app without losing the user's comments |
| `rand` | fresh seeds for new games |
| `env_logger` | log output |
| *(Phase 9)* `fluent` or `rust-i18n` | localisation |

#### CLI (`puzzles-cli`)
`clap`, `anyhow`, `rand`, `env_logger`; `puzzles-canvas` for `render`.

#### Dev, test and tooling
| Crate / tool | Use |
|---|---|
| `cc` | `c-oracle`: compile the C sources for FFI differential tests |
| `proptest` | property tests (core data structures, move codecs) |
| `insta` | snapshot tests (descriptions, solver output, draw traces after acceptance) |
| `egui_kittest` (0.36, `eframe` + `wgpu`) | UI tests of the real desktop app: widgets found through AccessKit, synthetic input, frames rendered with wgpu to PNGs for review (desktop shell decision) |
| `criterion` or `divan` | benchmarks (generation time per preset, replaces `benchmark.sh` timings) |
| `cargo-fuzz` + `arbitrary` | fuzzing save files and move strings (Linux/macOS CI) |
| `cargo-packager` (tool) | installers per OS (Phase 8) |

Not used: any async runtime (nothing in the app needs one).

### [DECISION 6] GUI front end (**decided**)
Two independent choices:

* **D6a, puzzle canvas: a `tiny-skia` pixmap.** It implements
  `DrawingApi` and exposes a pixel buffer. It knows nothing about the UI
  toolkit, so it's reused unchanged for headless snapshot tests,
  thumbnails and PNG export.
* **D6b, UI toolkit: `egui` via `eframe`.** The canvas is uploaded as a
  texture when `draw_update` marks it dirty.

Why a separate canvas: the back ends draw **incrementally**. `redraw`
repaints only the tiles that changed since its `game_drawstate` cache,
so earlier pixels must survive between frames. egui rebuilds and
re-renders the whole frame on every repaint, so drawing puzzles straight
into egui's `Painter` would lose everything not redrawn. Every C front end
already solves this with a backing store: a cairo image surface in
`gtk.c`, an offscreen canvas in `emcclib.js`, GDI bitmaps in
`windows.c`. tiny-skia is the Rust equivalent. It's a pure-Rust port of a
Skia CPU rasteriser subset (no C++ build dependency) and is deterministic
on every platform. Blitters become sub-rectangle pixmap copies. Text is
drawn with `ab_glyph` into the same pixmap.

Why eframe: one codebase for Windows, macOS and Linux (X11 + Wayland,
via winit), with system light/dark detection, native full-screen,
HiDPI, clipboard and IME. It also has a credible path to a web/wasm build later.
Its immediate-mode style suits the dynamic parts of the new UI
(config forms generated from `ConfigItem`s, the game library, overlays).

Rejected alternatives:
* *Canvas:* **egui renders into a persistent wgpu texture**
  (render-to-texture, no clear between frames, GPU copies for blitters).
  It's feasible, but needs more plumbing for no visible gain, since
  puzzle frames are cheap on the CPU.
* *Toolkit:* **iced**. Its model/update/view structure and built-in
  theming are attractive for a large app, but it's slower to build with,
  dynamic forms take more code, and the web story is less mature.
* *Toolkit:* **Slint**. Its GPLv3/royalty-free licensing adds friction for an
  MIT project.
* *Toolkit:* **`winit` + `softbuffer`**. We'd hand-build every menu, dialog
  and overlay, which works against the "modern UI" goal.
* *Toolkit:* ~~Native Win32 port of `windows.c`~~. Ruled out by the cross-platform requirement.

Consequence for the code layout: egui-specific code is confined to
`puzzles-desktop/src/ui/`. `app/` and the `puzzles-canvas` crate
(canvas crate decision) don't depend on egui,
which keeps them testable and would limit the blast radius of a
toolkit change.

---

## 6. Testing strategy (the backbone of the port)

1. **C oracle crate (`c-oracle`, dev-only).** A `build.rs` uses `cc` to
   compile the upstream `core` sources (from the submodule below) plus each
   game with `-DCOMBINED`, and adds a small C shim (`csrc/shim.c`)
   providing front-end stubs and flat functions:
   `oracle_random_bits`, `oracle_new_desc(game, params, seed)`,
   `oracle_solve(game, id)`, `oracle_execute(game, id, moves…)`,
   `oracle_redraw_trace(...)` (with a recording `drawing_api`),
   `oracle_colours(game)` (for palette parity and `classic.toml` generation), and so on.
   Rust tests call both implementations and compare.
   * It's cross-platform: `cc` picks MSVC on Windows, clang on macOS and
     gcc/clang on Linux, and the C sources are portable. It's gated behind
     a cargo feature (`oracle`), so contributors without a C toolchain can
     still run `cargo test`.
   * Its `build.rs` disables floating-point contraction
     (`-ffp-contract=off` for clang/gcc; MSVC stays at `/fp:precise`
     without `/fp:contract`), so results match Rust on x86 and ARM alike
     (see §3.5).
   * **C source: git submodule** `third_party/puzzles-c` (upstream
     `https://git.tartarus.org/simon/puzzles.git`, pinned to `616da16`, the
     commit analysed in `c-codebase-analysis.md`). CI on all 3 OSes checks
     it out with `submodules: true`. Bumping the pin is a deliberate change
     that re-runs the whole oracle suite. An env var `PUZZLES_C_SRC` can
     override the path for local experiments, for example pointing at
     another upstream checkout.
   * The submodule is only needed for the `oracle` feature. A plain
     `cargo build`/`cargo test` works without it.
2. **Golden corpus.** For every game and every preset, N seeds give the
   C-generated description and aux, solver output and `text_format`. These
   are generated once by the oracle and checked into `tests/corpus` as
   `insta` snapshots, so ordinary `cargo test` doesn't need a C compiler.
   The snapshots must pass **on all three OSes**, which is our
   proof that generation is cross-platform deterministic. (Checked:
   generators use only `f32` arithmetic and division, which IEEE 754
   makes identical everywhere. The one exception is Untangle, whose points
   start in a circle made with `sin` and `cos`. On macOS a few large boards
   get another circle; see "Untangle's circle" in the decision log.)
3. **Save-file round trip.** `icons/*.sav` (40 files) are loaded, replayed,
   redrawn (null and recording drawing) and re-serialised. The output must
   be byte-identical to C `fuzzpuzz`.
4. **Draw-trace parity (D1 level 2, a porting gate).** The
   `RecordingDrawing` trace of `redraw` for the same state/UI/tilesize
   must equal the C trace while a game is being ported. When the game is
   accepted, its oracle draw test is retired and the trace becomes an
   `insta` snapshot that we may update deliberately when graphics change.
5. **Move codec tests (D4).**
   * Corpus: every `MOVE` line in `icons/*.sav`, every move produced by
     oracle-driven random play, and every C `solve` output must satisfy
     `encode_move(decode_move(s)) == s` byte-for-byte.
   * Property: `decode_move(encode_move(m)) == m` for generated `Move`
     values (`proptest` strategies per game).
   * Differential fuzz: for mutated move strings, compare C's
     `execute_move` with Rust's `decode_move` + `execute_move`. Accept/reject
     and the resulting state must agree, except for documented strictness
     differences.
6. **Unit and property tests** for core data structures (`proptest`).
7. **Fuzz round trip** via `puzzles-cli roundtrip` over mutated save files
   (and `cargo fuzz` later, optional): no panics on untrusted input.
8. **Lints.** Workspace `[lints]` with clippy `all = deny`,
   `pedantic = warn` (with a short, documented allow-list for
   cast-heavy ported code: `cast_possible_truncation`, `cast_sign_loss`,
   `similar_names`, `too_many_lines`, used via `#[expect]` where local),
   and `unsafe_code = deny`, with exactly one opt-out: the FFI module of
   `c-oracle`. One command runs every check, locally and in CI:
   **`cargo xtask ci`** (format, clippy with `-D warnings`, all tests
   including the C oracle). `cargo xtask ci --no-oracle` skips the C tests
   on machines without a C compiler or the submodule.
9. **CI (GitHub Actions, `.github/workflows/ci.yml`)** runs
   `cargo xtask ci`, *including the oracle*, kept frugal because macOS
   runners are scarce:
   - **pull requests:** `ubuntu-latest` (gcc) and `windows-latest` (MSVC);
     PRs touching only docs (`docs/**`, `*.md`, `LICENCE`, `.claude/`,
     `.agents/`) don't run;
   - **macOS (clang on ARM) on demand:** a manual run
     (`gh workflow run ci.yml --ref <branch>`, macOS on by default) or
     `cargo xtask ci` on a Mac. Do it before merging changes where
     platform differences can bite: float or drawing code, anything near
     FMA, `c_ulong` or other C type widths;
   - **no test rerun after merging to `main`:** with squash merges the
     PR run already tested the same code. `main` only builds
     (`cargo xtask ci --build-only`: clippy and `cargo test --no-run`
     with the same flags) to fill the dependency cache, which only
     `main` saves and pull requests restore; CI builds keep line tables
     only, not full debug info. Before saving, `main` renews the dates of
     the packages' build folders, because the cache action deletes those
     older than a week when it restores them.

   Tests are built with light optimisation (`[profile.test]` in the root
   `Cargo.toml`), in CI and locally.

   Linux CI will also build the desktop app once it exists (needs the
   usual X11/Wayland dev packages).
10. **Theme tests.** Palette parity (`resolve(PALETTE, Classic)` == C
   `game_colours()`), theme completeness and contrast lint (D7d), and
   resolver unit tests (inheritance, overrides, OKLab adaptation).
11. **Front-end tests.** Unit tests cover `app/` (layout/zoom maths, input
    mapping per OS, session save/restore). **Canvas snapshot tests** render
    each game headlessly through the tiny-skia canvas in Classic, Light and
    Dark, and compare PNGs with a small tolerance. This works without a
    window on any CI OS.

A game counts as **done** (accepted as ported) when it passes: golden
descriptions for all presets × N seeds, solver parity, its `.sav` round
trip, move-codec corpus and property tests, draw-trace parity for a
scripted move sequence, palette parity under Classic, a review of its
canvas snapshots in every built-in theme, and manual play in the desktop
app. At acceptance, its draw-trace oracle test is converted to a snapshot (D1).

---

## 7. Phases

| Phase | Content | Exit criteria |
|---|---|---|
| **0. Scaffolding** | workspace, lints, toolchain pin, `third_party/puzzles-c` submodule at `616da16`, `c-oracle` crate (C `random`/SHA-1 bindings + shim build), `cargo xtask ci`, **3-OS CI matrix** | oracle tests (SHA-1 vectors, golden `random_bits`/`random_upto` sequences) pass on Windows, macOS and Linux |
| **1. Core algorithms** | port: random (on `sha1_smol`), misc, dsf, tdq, findloop (`petgraph` evaluated and rejected, see §5), matching, laydomino, divvy, latin. Adopt crates: `itertools` for combi, std collections + sorted-vec for tree234, `slice::sort_by` for sort.c; verify each against C | parity with C on property-generated inputs (including the crate-backed replacements); ports of `auxiliary/*-test.c` |
| **2. Engine + walking skeleton** | the rest of `misc.c` (see the mapping table in §3.3), `Game` trait (**with `PALETTE` specs and DPR-aware sizing from day one**), `palette!` macro, `puzzles-theme` (model, resolver, Classic generated from the oracle), `Drawing`, `Midend<G>` (undo/redo, anim timing, game-ID/seed parsing, serialise/deserialise, presets, prefs), erased `dyn Puzzle`, `puzzles-cli` (`generate`, `solve`, `roundtrip`), **nullgame + flip + fifteen + guess** | the 3 games pass the full "done" bar headlessly, including palette parity |
| **3. Desktop front end: foundation** | `puzzles-canvas` (tiny-skia + text + blitters, `puzzles-cli render`), eframe app on all 3 OSes: **fluid resize + HiDPI**, **themes (Classic/Light/Dark/Follow-system, user TOML + hot reload)**, **full-screen + immersive mode**, toolbar + per-OS shortcuts, simple game library, presets/custom-params/game-ID/seed dialogs generated from `ConfigItem`s, **user presets from `presets.toml`**, per-game prefs, save/load (incl. drag-and-drop), session restore, timer, status overlay | the Phase-2 games are playable and look right in every theme on Windows, macOS and Linux |
| **4a. Simple games** | sixteen, twiddle, flood, pegs, samegame, blackbox, netslide, cube, inertia, mosaic, unruly | done bar |
| **4b. Union-find family** | net, slant, range, filling, palisade, signpost, map, bridges, dominosa, tents, magnets, rect, galaxies, lightup, undead, tracks, pattern, untangle | done bar |
| **4c. Latin family** | towers, unequal, keen, singles, solo | done bar |
| **5. Grid family** | `grid` arena + 19 tilings (penrose, hat, spectre tables ported by a script), loopgen → loopy, pearl, **mines** | done bar, including hat/spectre `auxiliary` test parity |
| **6. CLI parity** | standalone solver/grader CLI parity (`-g`/`-v`), `benchmark` | output parity with the C `*solver` binaries |
| **7. Rules and controls panel** | convert each game's section of `puzzles.but` to Markdown (one-off script + manual review), render it in a collapsible side panel (egui markdown viewer), and show the controls for the current game. Hidden in immersive mode | all 40 games have a reviewed rules page; panel works on all 3 OSes |
| **8. Packaging and release 1** | `cargo-packager`: Windows MSI/zip, macOS `.app`/`.dmg`, Linux AppImage/Flatpak/`.deb`; file associations for `.sav`; signing/notarisation when we're ready | installable artifacts from CI for all 3 OSes → **release 1** |
| **9. After release 1** | **printing** (`ps.rs` + `printing.rs` → `.ps`, plus PDF; several puzzles per page, optional solutions), **web/wasm build** (eframe), and the §4.4 "later" items, prioritised then: library thumbnails + search, statistics, touch/pen, accessibility extras (high-contrast/colour-blind themes, reduced motion, AccessKit), localisation, in-app theme editor, command palette | per feature; printing output checked against C PostScript via the oracle |

Phases 4a–4c can run in parallel once Phase 2 is stable, because each
game is an independent module with its own oracle tests. Phase 7 can
run alongside Phases 4–5. Front-end and game work only meet at the
`dyn Puzzle` API.

### Porting recipe for one game
1. Reference the C source, don't copy it. The pinned submodule
   (`third_party/puzzles-c` @ `616da16`) is the canonical reference.
   Each game module starts with a header such as
   `//! Port of third_party/puzzles-c/net.c (upstream 616da16).`, and
   non-obvious functions note their C origin
   (`// C: net.c, new_game_desc()`). Correctness is proven by the oracle
   tests, not by line-by-line comments.
   Skip the out-of-scope `#ifdef` paths (`EDITOR`,
   `STANDALONE_PICTURE_GENERATOR`, `STANDALONE_SOAK_TEST`,
   `STANDALONE_OBFUSCATOR`). `STANDALONE_SOLVER` code is ported into
   `pub` solver functions for `puzzles-cli`. Port `Params` + encode/decode
   + presets first, then add golden tests for encode/decode. Custom
   dialogs list Width before Height (field order decision; in C only
   Mosaic differs). Register the
   game in `puzzles_games::GAMES` with upstream's `DESCRIPTION` and
   `OBJECTIVE` from `CMakeLists.txt`, and add its comparison test
   `<game>_parity` to the list in `c-oracle/tests/parity.rs`. Run it alone with
   `cargo test -p c-oracle --features oracle <game>_parity`.
2. Port `validate_desc`, `new_game`, `State`, then the generator (`new_desc`)
   and solver. The golden descriptions must match.
3. Define the `Move` enum from the cases in C's `execute_move` (and the
   strings `interpret_move`/`solve` build), and write
   `encode_move`/`decode_move`. The codec corpus and property tests must pass.
   Then port `interpret_move`/`execute_move`/`Ui`. The `.sav` replay must match.
4. Port the palette: classify each C colour as Role / Series / Derived /
   Specific in `palette!`. Look for colours that do several jobs and for
   text drawn on more than one background, list them with a
   recommendation, and let the user decide which to split ("One palette
   entry per job" in the decision log). Palette parity under Classic
   must hold. Add the game's table to `docs/themes.md` (the conformance
   test prints it).
5. Port drawing. The draw trace must match. Review the canvas snapshots
   in every built-in theme, and add `[game.<name>]` theme overrides
   where the auto-adapted colours are poor. In Dark, check that text,
   lines and symbols have good contrast with each background they are
   drawn on ("Dark contrast and line widths" in the decision log).
6. Delete the dead C idioms (manual free, sentinels) and run clippy.
7. Play it in the desktop app on at least two OSes. Windows play is
   postponed (2026-12-24) until a Windows machine is at hand; note in §8
   which games still need it.
8. Fix what C draws badly on a large or high-density screen. List what the
   play test showed, with before and after pictures, and let the user
   decide ("Graphics fixes per game" in the decision log). Where a line's
   width is open to choice, recommend the thicker one. Keep the draw
   traces equal to C's at the normal tile size if possible, limit the
   parity test to the sizes that still match, and add canvas snapshots at
   a larger one.

---

## 8. Status

**All planning decisions are made** (2026-11-25); see the decision log
at the top.

**Progress**
- **Phase 0: done** (2026-11-25). Workspace, `c-oracle`, `cargo xtask ci`;
  CI green on Ubuntu, Windows and macOS.
- **Phase 1: done** (2026-11-25):
  - `random` (`RandomState`, on `sha1_smol`; parity with C for call
    sequences, encode/decode and counter carries, property-tested);
  - `dsf` (`Dsf`/`MinDsf`/`FlipDsf` + `DisjointSets`; parity with C for
    canonical elements, sizes, minima and flips after arbitrary operation
    sequences, copies and long chains);
  - `tdq` (`TodoQueue`; parity with C for pop order after arbitrary
    push/pop/fill sequences and repeated ring-buffer wraparounds);
  - `misc`, engine-independent part (`RandomState::shuffle`, bitmap
    obfuscation, lenient hex, `n_times_root_k`, `env_bool`; parity with C
    including exhaustive `n_times_root_k` over ±20,000 × k 1–12). The rest
    of `misc.c` moves to Phase 2;
  - `findloop` (`LoopFinder`, ported after rejecting `petgraph`; parity with
    C for the loop flag and every pair's loop-edge and bridge answers,
    including side sizes, on random and grid-shaped graphs);
  - `matching` (`Matcher`, Hopcroft–Karp; parity with C for the count,
    both partner arrays, the maximality witness and the generator state
    after randomised runs, on random graphs of every density with empty
    sides and repeated edges, reused matchers, `latin.c`-style row-by-row
    generation and upstream's 256 + 256 subset graph);
  - `laydomino` (`domino_layout`; parity with C for the layout and the
    generator state on every grid up to 16 × 16, random grids up to
    24 × 24, layout sequences from one generator and large grids);
  - `divvy` (`divvy_rectangle`/`try_divvy_rectangle`; parity with C for
    success or failure, every square's representative and the generator
    state, on every rectangle up to 8 × 8 with every divisor of its area,
    random shapes up to 12 × 12, Solo jigsaw and Palisade sizes, the
    retry loop, and runs of failing attempts);
  - `latin` (`LatinSolver` + `LatinRules`, `generate`, `generate_rect`,
    `has_latin_counts`; parity with C for generated squares and rectangles
    with the generator state, every strategy step on random candidate
    cubes, and full solves with test game rules, comparing outcome, grid,
    cube and the exact sequence of game callbacks, including fresh or
    shared contexts while guessing; a coverage test checks every solver
    path is reached). Its `SolverLog` text matches C's
    `STANDALONE_SOLVER` output byte for byte on a checked-in fixture;
  - crate-backed replacements: `itertools::combinations` for `combi.c`
    (identical for every r of n up to 12), `sorted_set` (`sorted-vec` +
    `find_rel`) for `tree234.c` (identical results and contents after
    every step of random add/delete/index/relation sequences, including
    which of two equal elements is kept), and `sort::heap_sort_by` for
    `arraysort` (identical order of tied elements).

  Notes for later game ports, found on the way:
  - Lightup: C's `discount_clue` can call `new_combi(n + 1, n)` once a
    light already sits next to the clue, which trips C's `r <= n`
    assert; `combinations` just yields nothing there. Check when porting.
  - Keen, Towers, Unequal: `LatinRules::is_valid` runs only on complete
    grids, so a validator that rejects every grid below a guess makes the
    search enumerate all of them, in C as in Rust.
  - `qsort` call sites (10 games): libc's tie order differs between
    platforms, so check each comparator for ties (§3.5).
  - Flip: random shapes on 1 × 2 and 2 × 1 grids can never pass C's
    "no two shapes alike" check, so generation never ends there, in C as
    in Rust. The desktop app's cancellable generation thread covers it.
  - C's mid-end only survives the call orders its front ends use; the
    Rust one accepts any order. In C: `midend_size` before the first game
    crashes (it sizes a missing draw state); a seed game ID followed by a
    parameters-only one, then New Game, generates from a NULL seed;
    Restart after a parameters-only game ID restarts from a NULL
    description, and after new parameters from a description that may
    not match them; `midend_get_game_id` asserts in between. Rust works,
    does nothing, or answers `None` there (documented on each method).
  - C keeps the pixel ratio of a user-chosen tile size in an `int`; Rust
    keeps it exactly (UI only).
  - Loaded move strings are written back canonically (D4): a hand-edited
    file with a lenient move, such as Flip's `S2…`, re-saves as `S1…`.
    C copies the text. Files C writes re-save byte for byte.
  - `%g` of a NaN `TIME` is platform-dependent in C (`-nan` on glibc);
    Rust always writes `nan`.
  - `%g` on macOS (libc seen on 27.2) keeps trailing zeros when the
    value is an exact tie that rounds down to even (`1000005` →
    `1.00000e+06`, not `1e+06`); glibc and MSVC follow the C standard,
    and so does Rust. A save file's `TIME` differs only for such a tie of
    at least 1,000,000 s, and Rectangles' expansion factor only for one of
    at least 1,000,000; the oracle tests normalise macOS's output.
  - Guess: C submits on Enter with the cursor on the marking pegs even
    when the guess isn't markable. Its `execute_move` takes repeated
    colours and all-blank rows, so those are real moves in both (the
    port refused them until CI found a hint, a drag and Enter
    submitting a repeat); a row with blank pegs
    where blanks aren't allowed makes C's mid-end abort, and the port
    only shows the cursor there. With the
    cursor on the marking pegs, C's `d` reads (and may write) past its
    peg array; the port does nothing. As in C, keypad digits don't place
    pegs, and with 10 colours `:` places colour 10.

- **Phase 2: done** (2026-11-27):
  - core types (`button`, `config`, `preset`, `game` result types,
    `palette` + `palette!`, `drawing` with blitter handles,
    `Drawing` helpers, `NullDrawing`/`RecordingDrawing`, and
    `misc::move_cursor`; parity with C for button codes and macros,
    `button2label`, `move_cursor`, and random sequences of drawing calls
    and helpers through `drawing.c` and a C recording drawing API, whose
    trace text matches `RecordingDrawing` byte for byte);
  - the `Game` trait (`game`), C's number parsing (`parse`), nullgame and
    Flip (`puzzles-games`). The oracle compiles C games with `COMBINED`
    and drives them through a generic harness (`csrc/game_harness.c`,
    `CGame`/`CSession`), and `tests/common` runs a Rust game beside it
    (`Pair<G>`), reusable for every game. Flip matches C for presets,
    parameter decoding/encoding/validation of arbitrary strings, every
    preset's descriptions over 25 seeds and random sizes up to 8 × 8,
    description validation of mutated descriptions, and random play
    scripts (clicks, keys, solver, raw and malformed move strings)
    compared step by step: move strings, states, animation and flash
    lengths, every animation and flash frame's draw trace, and the
    status bar. A conformance test checks every game's `CAN_*` consts,
    parameter round trips, presets and palette. Flip's palette parity
    waits for the theme crate; its golden corpus (`insta`), `.sav`
    round trip and desktop play complete its done bar later in Phase 2
    and Phase 3.

  - the mid-end (`midend`: `Midend<G>`, save files, preferences,
    `MidendOptions`), `erased::Puzzle` and the game registry. The oracle
    compiles `midend.c` behind a minimal C front end
    (`csrc/midend_harness.c`, `CMidend`). With Flip, random front-end
    scripts (sizing, new games, keys and mouse with modifiers, timer,
    undo/redo including New Game undo, restart, solve, game IDs,
    presets, parameters, dialogs, preferences, save and reload) match C
    after every step: the whole save file, key results, timer requests,
    undo/redo availability, status, text, game ID and seed, preset, tile
    size, cursor, status bar and full redraws. Damaged save files (by
    byte and by whole line) and preference files load with C's verdict
    and message, `identify_game` agrees, upstream's `icons/flip.sav` and
    `nullgame.sav` re-save byte for byte, and `flip.sav`'s seed
    regenerates its description.

  - the theme crate (`puzzles-theme`: `Rgb` in C's `f32`, the TOML
    model with CSS or float-triple colours, `ThemeSet::resolve` with
    `extends`, local overrides and derived colours, C's bevel
    arithmetic) and the Classic theme, generated from the C colours by
    `c-oracle/tests/theme_parity.rs` (which also checks the checked-in
    file is current). Flip's and nullgame's palettes resolve under
    Classic to C's `colours()` within 1e-6 (Flip's `bg / 3` against
    `bg * (1/3)` differs in the last bit); the bevel matches C bit for
    bit. Classic's role values follow a survey of the 40 C palettes
    (most common value per role, from the 0.9 background); Done,
    Selected and Faint are provisional until a game using them is
    ported. Series get values with the first game using them (Guess).
    Note: with 0.9 grey, C's `game_mkhighlight` moves the background
    itself to about 0.833, so bevelled games will get a background
    override.

  - the CLI (`puzzles-cli`: `generate`, `solve`, `roundtrip`; the
    commands are library functions the binary calls), and
    `Midend::current_move` (C's `movestr` of the current position).
    `roundtrip` matches C's `fuzzpuzz` byte for byte, error for error,
    on upstream's `flip.sav`, saves after random play and damaged
    copies; `generate` matches C's mid-end on every preset with random
    seeds. The games are found by name or key in any case.

  - Fifteen (`fifteen`), and the golden corpus: `puzzles-games/tests/
    corpus.rs` keeps an `insta` snapshot per game (every preset × seeds
    0–9: description, aux, solver move, start as text), and
    `c-oracle/tests/corpus_parity.rs` requires each snapshot to equal the
    corpus built from C, so ordinary `cargo test` checks generation
    against C on every OS. Fifteen matches C for presets, parameter
    strings, descriptions (preset over 50 seeds, random sizes up to
    9 × 9), mutated descriptions, random play scripts (clicks, arrows,
    the `h` hint, Solve, raw moves) with every animation frame (the
    shared driver now also draws frames near an animation's end) and the
    status bar, hint-key solving, the "Sense of arrow keys" preference
    through both mid-ends, palette parity (Classic gains a background
    override: C's `game_mkhighlight` moves 0.9 to 0.8333), its corpus,
    and upstream's `fifteen.sav` (66 positions) re-saved byte for byte
    like `fuzzpuzz`. Where C asserts in the hint strategy (typed-in
    unsolvable positions only), the hint does nothing.

    Done bar so far: Flip and Fifteen pass everything that runs
    headless (golden corpus, solver, `.sav` round trip, move codec,
    draw traces, palette parity); canvas snapshots and manual play come
    with the desktop app (Phase 3).

  - Guess (`guess`): the first game with a colour series (Classic gains
    `pieces` from it), saved UI (`encode_ui`/`decode_ui`), a runtime
    preference toggle (`l`), the hint search and dragged pegs with a
    blitter. It matches C for presets, parameter strings, descriptions
    (both presets over 50 seeds, random parameters), mutated
    descriptions, random play scripts with drags, right-clicks, digits
    (`:` and keypad digits included), hints, labels and raw moves,
    playing by hints, deleting pegs, the saved UI and `show-labels`
    through both mid-ends, damaged UI lines, its corpus, palette parity
    and upstream's `guess.sav`. The shared driver now also compares each
    game's saved UI after every step, and accepts a port's answer where
    C makes a move its own `execute_move` rejects (C's mid-end would
    abort there).

    Done bar: Flip, Fifteen and Guess pass everything that runs
    headless; canvas snapshots and manual play come with the desktop app.

- **Phase 3: done** (2026-11-28; order in the decision log):
  - user presets, engine side: `MidendOptions::extra_presets` is a
    `PresetMenu<String>` of parameter strings, decoded and validated
    when the mid-end builds its menu (invalid ones dropped, submenus
    kept as in C). `parse_env_presets` is C's `<GAME>_PRESETS` parsing,
    which `from_lookup` uses; front ends put their presets file's
    entries before it. Titles may now contain `:`.
  - `puzzles-canvas`: tiny-skia drawing of every `DrawingApi` call
    (canvas details decision), text with the bundled Inter Bold and
    JetBrains Mono NL Bold (`assets/fonts/`, OFL), blitters freed once
    the game drops them, dirty-area tracking for the screen upload, and
    `text_fallback` by font coverage. tiny-skia 0.12 blurs a path's
    implicit closing edge by a quarter pixel, so polygons draw it
    explicitly. `puzzles-cli render` writes a new game or a save file's
    position as PNG (`--tilesize`, `--size WxH`, `--scale`, `--theme`).
    Canvas snapshots of Flip, Fifteen and Guess in Classic (start
    positions, moves, upstream icons at 1× and 2×, a dragged peg over a
    blitter, peg labels).

  - the desktop shell (`puzzles-desktop`): an eframe 0.36 window
    (wgpu) with the game library, a toolbar (Phosphor icons, tooltips
    with the OS's shortcut), the puzzle canvas sized to the window in
    physical pixels, centred on whole pixels and uploaded only where it
    changed, keyboard and mouse input with drags, animations and the
    timer, a status bar, and New Game on a worker thread behind a
    "Generating…" overlay with Cancel. `app/` (layout maths, commands,
    the `Session` owning the mid-end, canvas and generation) has unit
    tests, including generation off the UI thread; `ui/` has tests for
    the input and shortcut tables. In the core: the split New Game
    (`begin_new_game`, `NewGameJob`, `finish_new_game`) and
    `defer_new_game` / `KeyResult::NewGame`. Bundled Inter and JetBrains
    Mono NL Regular for the app's own text. `egui_kittest` UI tests open
    games from the library, play with the mouse and keys, and use the
    toolbar, shortcuts and `n`; their screenshots found two bugs before
    any manual run: Inter shadowed the Phosphor icons (now drawn in a
    Phosphor-only family) and selectable labels swallowed clicks on the
    library rows. Checking the real window on macOS (computer use, on a
    throwaway `target/debug/PuzzlesDev.app` bundle, since only bundled
    apps can be driven) found a third: dragging Guess pegs left dashes on
    screen. The canvas was right, but its shapes reach a pixel past the
    `draw_update` areas games report (a hint in C), so the screen upload
    missed them. The canvas now records the bounds of everything it
    draws; `dragging_leaves_nothing_behind_on_screen` renders the app
    with wgpu and compares the screen with the canvas (20 stale pixels
    before the fix, none after). The app also repaints when input left
    the puzzle with changes to draw.

  - dialogs and presets (`ui/dialogs`): the Type and Game menus,
    `presets.toml` re-read when the Type menu opens (errors listed in
    the menu with their line), modal dialogs for Custom parameters, game
    IDs, random seeds and preferences generated from `ConfigItem`s,
    copying IDs to the clipboard, and preferences saved per game in C's
    format in the app's folder and loaded when a game opens. In the core:
    `Midend::set_extra_presets` and `check_params`. Tests never touch the
    user's folder (`PuzzlesApp::with_dirs`). A flaky UI test found that
    egui moved keyboard focus off the puzzle on an arrow key, so the next
    arrow was lost: the puzzle re-requested focus every frame (which
    drops egui's focus lock) and only while `egui_wants_keyboard_input`
    was false (never, once it had focus). It now keeps focus unless a
    dialog or menu is open; a regression test replays the board. The
    real-window check (computer use) confirmed the menus, live reload of
    `presets.toml`, the clipboard, pasting a game ID and preferences
    applying at once, and found two dialog flaws, now fixed and tested:
    the first field wasn't selected on opening (typing "0" over "8" gave
    80), and the button row took the dialog's whole height.

  - themes (`ui/themes`): Light (flat, extends Classic) and Dark
    (extends Light) built in; dark themes mirror what they take from a
    light one around the background in OKLab (`puzzles_theme::Mirror`,
    on the `palette` crate), and Dark gives Flip its own colours so lit
    lights stay light. A `[ui]` section (`panel`, `text`, `accent`) and
    `ThemeSet::ui_colours` colour egui. The lint test checks every role
    and Classic's series in every theme, every role set by dark themes
    themselves, and WCAG contrast in Light and Dark. Canvas snapshots of
    the three games in Light and Dark. In the app: one Settings dialog
    (gear in the toolbar and the library; Appearance plus the open game's
    preferences), Follow system by default (egui's `system_theme`),
    `settings.toml` with the theme choices, and user themes in `themes/`
    watched with `notify` and applied live. UI tests cover following the
    system, choosing and saving a theme, and a user theme applied while
    the app runs. The real-window check (macOS, computer use) confirmed
    following the system's Dark mode, the Settings dialog, and choosing
    Classic with a game preference (applied at once, saved), and a user
    theme picked up from `themes/` and then edited while the app ran
    (recoloured with no click). It found two bugs, fixed: controls hidden
    against Classic's grey panel (control backgrounds now derive from the
    panel and text colours), and a drop-down opened a second time in a
    dialog drawn behind it. egui raises the layers that ask for it at the
    end of a frame in their old order; a reopened dialog had moved above
    the list's old layer, and with real input timing both asked in the
    same frame, so the list was open but hidden. Visible foreground
    layers are now sublayers of the open dialog
    (`dialogs::keep_popups_above`), always drawn directly above it.
    Logging in the real window found it; the harness doesn't reproduce
    it.

  - persistence (`ui/persistence`): every game's session in
    `sessions/<game>.sav`, resumed when the game opens, written a second
    after a change, on leaving the game and on exit; `settings.toml`'s
    `last_game` reopens the last screen at launch. Save… and Load… (Game
    menu, Cmd/Ctrl+S and +O, Load also in the library) through
    `egui-file-dialog`; a saved game dropped on the window or named on
    the command line opens in its game. The window's place is eframe's
    (`app.ron`). In the app: `SaveFile` (identify the game, size limit),
    `Session::resume`/`load`/`save_as`/`autosave`. UI tests restore a
    game across launches, save and load through the real dialogs, and
    drop files on the window; screenshots of both dialogs. They found
    that Escape didn't close the Load dialog: the crate ignores Escape
    while any widget has focus, and the puzzle kept it, so the app now
    releases focus when a file dialog opens (Escape in the Save dialog
    first leaves the name field). The crate's search field is egui's
    near-black canvas in every theme, unreadable in light ones, so it is
    hidden; the play test found its path editor has the same problem, so
    that is hidden too, with its `/` and `~` keys (still so in 0.16). The real-window check (macOS, computer use) confirmed the
    autosave a second after Solve with the app idle, the window's moved
    and resized place and the solved Flip game coming back after Quit,
    upstream's `fifteen.sav` opened from the command line, and Escape
    closing the Load dialog. It also showed a cost of an in-process
    dialog: listing Documents (or Desktop, Downloads) makes macOS ask the
    user to allow the app into that folder, which the system's own
    panels never do.

  - full screen, immersive mode, zoom and pan (`ui/fullscreen`): the
    toolbar is now a list of tools in `ui/toolbar.rs`, drawn as a panel
    or, in immersive mode, over the puzzle while revealed (`app/immersive`
    times it); the zoom menu, full-screen and immersive buttons join it.
    `app/zoom` holds the zoom factor, the capped layout area and the
    scroll offset that keeps the point under the pointer in place; the
    puzzle view lays the game out in the zoomed area and shows it in a
    scroll area, still on whole physical pixels. `Outcome::Unused` passes
    the mid-end's `Unused` up, so Escape reveals the toolbar only when
    the game has no use for it. Unit tests cover zoom steps and caps,
    anchoring, the reveal timer, and each OS's shortcuts matched through
    egui (Ctrl+Cmd+F vs Cmd+Shift+F, = and + for zoom in); UI tests zoom
    by keys and pinch, scroll, play while zoomed, keep the zoom over New
    Game, and enter, reveal and leave immersive mode across launches.
    The screenshots found egui's scroll-area edge fade dimming the
    zoomed puzzle; it is off. The real-window check (macOS, computer use)
    confirmed full screen restored at launch, left by the toolbar button
    and entered with Ctrl+Cmd+F (native Spaces), immersive mode with the
    status overlay, Escape revealing the toolbar in Fifteen, crisp zoom
    and wheel scrolling. It found that in macOS full screen the pointer
    at the top of the screen brings macOS's menu bar and title bar,
    which cover the top of the window, so the toolbar never came back.
    In macOS full screen the toolbar now shows below that title bar and
    the band that reveals it moves down with it (`immersive::Band`);
    rechecked in the real window.

  - manual play (the play test): a 39-check list covering the library
    and window, the three games, menus and dialogs, themes and settings,
    saving and restoring, and full screen, immersive mode and zoom,
    played with a release build on macOS (Claude, in the real window
    with computer use, plus pinch zoom by hand) and on Windows (by
    hand). It found six problems, each fixed in its own PR and rechecked
    on both OSes: Dark reversed Guess's feedback pegs (#32, plus a lint
    test over every theme); zoom stopped at 137% in a maximised Retina
    window (#33, a 32-megapixel budget); the immersive status overlay
    wrapped every few letters (#29); a narrow window cut off the
    toolbar (#34, compact menus and a 420 pt minimum); the file dialog's
    path editor was unreadable in light themes (#31); and a cancelled
    New Game kept its choice, behind which a pending seed or game ID left
    the shown game undescribed, so leaving or quitting while generating
    could autosave a session that couldn't be resumed (#30, the
    mid-end's `Shown` record and `cancel_new_game`). Everything passes on
    both OSes; on macOS, following the system appearance and dropping a
    file from Finder were checked on Windows instead. Along the way CI
    became a few minutes instead of 10 to 15: `main` now fills the
    dependency cache (#28).

- **Phase 4a: in progress** (the simple games, each by the porting
  recipe in §7):
  - Mosaic (`mosaic`, #35): **done** (2026-11-28). Matches C for presets, parameter strings, the
    Custom dialog through both mid-ends (C's Height and Width swapped
    before comparing), descriptions (presets, random sizes up to 14 × 14
    with and without aggressive generation), mutated descriptions, random
    play scripts (presses, drags and releases of both buttons, arrows,
    selects, solver calls, raw toggles, drags painting any value, solve
    strings and junk) with every flash frame and the status bar, winning
    by clicks, a drag straight after a release, its corpus, palette
    parity, upstream's `mosaic.sav` through `fuzzpuzz`, and a save file
    whose squares hold odd values drawn from scratch. Palette: unmarked
    and blank squares are `Specific`, black squares `Filled`, satisfied
    clues `Done` (C's grey is a Classic override; Light and Dark show
    their green). Clue text has a colour per square colour it is drawn
    on, so a theme can make it stand out on each (decided 2026-11-28,
    after a user theme with very different squares couldn't): plain text
    on undecided, white and black squares (`Specific`:
    `text_on_unmarked`, `text_on_blank`, `text_on_marked`), satisfied
    text on white and black squares (`Done`: `solved_on_blank`,
    `solved_on_marked`); errors stay one `Error` colour. In C plain text
    uses aliases of the square colours (`COL_TEXT_DARK = COL_MARKED`) and
    satisfied text one colour; the shared driver
    (`Pair::with_c_colours`, `CColours`) and the theme parity test map
    the port's entries back to C's indices. Canvas snapshots
    in Classic, Light and Dark.
    Played in the desktop app on macOS and Windows (by hand).

    Notes, found on the way:
    - C's solve move reader (`execute_move`, `s…`) never returns from a
      string with more hex digits than the grid needs, beyond one
      (`bits` stops falling once the grid is full, so it stops reading);
      only a damaged save file has one. The port ignores the extra
      digits; the parity scripts stay within C's limit.
    - C accepts any move string starting with an unknown letter, or
      empty, as a recount of the clues left. The port reads it as
      `Move::Recount` and writes it back as the empty move.
    - A drag move's last field is stored in a square unchecked, so a
      file can give a square any `char` value; C's arithmetic, drawing
      flags and its -1 "never drawn" sentinel then apply as they are, and
      the port keeps them (squares are `i8`, C's signed `char` on every
      platform CI covers; Linux on ARM has an unsigned `char`).
    - Move fields C reads as bare digits wrap past 9 digits (`atoi`, see
      `parse`); the port writes them back as unsigned 32-bit numbers,
      which read back the same.
    - Generation in a debug build is slow for 25 × 25 (about 1.6 s per
      puzzle, 0.1 s in release), so the corpus test takes about 16 s.

  - Unruly (`unruly`, #36): matches C for presets, parameter strings (unknown
    difficulty letters by verdict only: C's `encode_params` reads past
    its letter table for one), the Custom dialog through both mid-ends,
    descriptions (presets, random sizes up to 12 × 12 in every difficulty
    and unique-rows mode), mutated descriptions, random play scripts
    (every mouse button and key Unruly takes, with modifiers, which it
    strips; solver calls, raw place and solve strings, junk) with every
    flash frame, winning by clicks, its corpus, palette parity and
    upstream's `unruly.sav` through `fuzzpuzz`. The solver's reasoning
    (C's `STANDALONE_SOLVER` output) goes to a `SolverLog` through the
    public `unruly::solve` and `unruly::generate`; its text is compared
    with C's in Phase 6. Palette: the two square colours are the
    `Binary` series (Classic gets C's, white being C's 0.95 moved to
    0.83 by `game_mkhighlight_specific`; Light and Dark define their
    own), their bevels `Derived` highlights and lowlights, empty squares
    `Specific`. In C the bevel colours are also the completion flash's
    two frames; kept so (decided 2026-11-28: the flash isn't worth
    entries of its own). Canvas snapshots in Classic, Light and Dark.
    Played in the desktop app on macOS (by hand); Windows is still to
    do.

  - Sixteen (`sixteen`): matches C for presets, parameter strings, the
    Custom dialog through both mid-ends, descriptions (presets over 50
    seeds, random sizes up to 10 × 10 with and without shuffling moves),
    mutated descriptions, random play scripts (clicks on and around the
    arrows, arrow keys with Ctrl and Shift, tile and position locks,
    keypad digits, solver calls, raw slides and junk) with every
    animation and flash frame, winning by clicks, frames in the middle of
    slides, undos and redos through both mid-ends, its corpus, palette
    parity and upstream's `sixteen.sav` through `fuzzpuzz`. Palette: C's
    four colours, plus entries for what C draws in the bevel and text
    colours: `arrow`, `arrow_outline`, `cursor_arrow`, `cursor_tile` and
    `text_on_cursor` (decided 2026-12-24: with C's colours the keyboard
    cursor was nearly invisible in Dark). Canvas snapshots in Classic,
    Light and Dark, with the cursor on a tile and on an arrow. Played in
    the desktop app on macOS (real window, computer use); Windows is
    still to do.

    Notes, found on the way:
    - When the keyboard slides a held tile over the right or bottom edge,
      C writes the distance with its sign (`R0,+1`). `Move::Slide` keeps
      that sign (`plus`), so save files match byte for byte.
    - C accepts slides by several squares, which only a hand-edited file
      holds. One by a divisor of the line's length moves only some of its
      tiles, and the port does the same. C asserts while animating such a
      slide round the edge; the port draws it. The parity scripts compare
      these moves, and Solve, without animation (`Pair::animates`).
    - A keypad digit with a tile or position held is a real move that
      moves nothing (`C0,0`), in C as in the port.

  - Twiddle (`twiddle`): matches C for presets, parameter strings, the
    Custom dialog through both mid-ends, descriptions (presets over 50
    seeds; random blocks up to 5 × 5 in grids up to 9 × 9, with every
    option), mutated descriptions, random play scripts (clicks, arrow and
    select keys, letters, keypad digits, solver calls, raw turns and junk,
    on generated descriptions and on any valid one) with every animation
    and flash frame, winning by clicks, frames in the middle of turns,
    undos and redos through both mid-ends, its corpus, palette parity and
    upstream's `twiddle.sav` through `fuzzpuzz`. Palette: C's eight
    colours, plus `orientation` for the triangle that shows which way up a
    tile is, which C draws in one of the shades its edges take while
    turning (decided 2026-12-24). Canvas snapshots in Classic, Light and
    Dark, with the cursor and with a block partway through a turn. Played
    in the desktop app on macOS (real window, computer use); Windows is
    still to do.

    Notes, found on the way:
    - The two shades of a turning tile's edges are `Specific` colours, not
      `Derived` from the background as in C: mirroring for a dark theme
      would make the lighter one darker than the face and the darker one
      lighter.
    - Twiddle is the first game whose drawing calls `sin` and `cos`. C's
      `tgmath.h` makes them the `f32` functions, as `f32::sin` and
      `f32::cos` are.
    - A tile number of 2^29 or more overflows C's packed `int`; the port
      wraps the same way. When such a tile packs to -1, C takes it for a
      square not drawn yet and paints it on every redraw; the port doesn't
      (the picture is the same).

  - Flood (`flood`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and so the solver's move
    counts (presets over 20 seeds; random sizes up to 10 × 10 with 3 to 10
    colours), mutated descriptions, random play scripts (clicks, arrow and
    select keys, solver calls, raw fills and solutions, junk, on generated
    descriptions and on any valid one) with frames of both flashes, winning
    and losing by clicks, following a solution with undo and redo through
    both mid-ends, its corpus, palette parity and upstream's `flood.sav`
    through `fuzzpuzz`. Palette: C's fourteen colours, plus `cursor` and
    `next_move` (the dot on the squares a solution fills next), which C
    draws in the lines' colour (decided 2026-12-24). Canvas snapshots in
    Classic, Light and Dark, with all ten colours and both marks. Played in
    the desktop app on macOS (real window, computer use); Windows is still
    to do.

    Notes, found on the way:
    - The two marks are `Specific` colours, not the `Cursor` and `Hint`
      roles: they are drawn on squares of ten colours, where a blue cursor
      or an amber dot gets lost. A theme that extends Light or Dark inherits
      them, which it wouldn't as overrides.
    - A typed-in grid of one colour isn't complete until a move is made. C's
      Solve returns a string it never wrote there; the port answers "Puzzle
      is already solved".
    - C keeps the colours of a solution read from a file in a `char`, so 257
      is colour 1. The port reads them the same way and writes back 1.
    - A leniency near 2^31 overflows C's move limit; the port stops at the
      largest one a description can hold.

  - Pegs (`pegs`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions (presets over 100 seeds;
    every cross and octagon, random boards up to 16 × 16), mutated
    descriptions, random play scripts (drags on and off the board, with
    arrow keys and moves in between, clicks, arrow and select keys, raw
    moves and junk, on generated descriptions and on any valid one) with
    frames of the flash, winning by mouse and by keyboard, drags cut short
    by undo and redo through both mid-ends, its corpus, palette parity and
    upstream's `pegs.sav` through `fuzzpuzz`. Palette: C's five colours,
    plus `hole` and `cursor_hole`, which C draws in the two bevel colours
    (decided 2026-12-25: in C's colours the cursor on a hole was nearly
    invisible in Light and Dark). The flash's two frames still share the
    bevel colours.
    Canvas snapshots in Classic, Light and Dark, with a dragged peg and
    with the cursor on a hole, on a peg and on a peg chosen to jump.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - Pegs is the first ported game without a solver. The oracle's
      `solve` answers for such games with the port's
      `GameError::unsupported()` message, since C has no function to call.
    - C asserts when the peg being dragged is chosen with the keyboard;
      the port draws the hole it was lifted from. The parity scripts keep
      the select keys out of drags.
    - C's generator keeps its possible jumps in two trees, by place and by
      cost. The port keeps one sorted set per cost, which gives the same
      jump for the same random number.

  - Same Game (`samegame`): matches C for presets, parameter strings, the
    Custom dialog through both mid-ends, descriptions (presets over 50
    seeds, both soluble and random; random sizes up to 10 × 10 with 2 to 9
    colours), mutated descriptions, random play scripts (clicks, arrow and
    select keys, raw moves and junk, on generated descriptions and on any
    valid one) with frames of the flash, clearing the grid and getting
    stuck by mouse and by keyboard, undo and redo through both mid-ends,
    its corpus, palette parity and upstream's `samegame.sav` through
    `fuzzpuzz`. Palette: C's fourteen colours, plus `cursor`,
    `cursor_empty` and `cursor_selected`, which C draws in the two bevel
    colours (decided 2026-12-25: in C's colours the cursor on an empty
    square was nearly invisible in Light and Dark). The flash's two frames
    still share the bevel colours.
    Canvas snapshots in Classic, Light and Dark, with all nine colours, the
    cursor on each kind of square, both flash frames and a stuck grid.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - The squares take the `pieces` colours nearest to C's instead of the
      first nine in order, so colour 1 is blue in every theme. The series
      has no second violet, so colour 7 is orange outside Classic.
    - C checks each domino its generator inserts and asserts that removing
      it gives the previous grid. The port makes that check in a unit test.
    - A move from a save file can name any squares, even empty or repeated
      ones, and each mention counts for the score, as in C.
    - Same Game is the first ported game with a space in its name. Its key
      in themes and file names is `samegame`.

  - Black Box (`blackbox`): matches C for presets, parameter strings, the
    Custom dialog through both mid-ends, descriptions (presets over 500
    seeds; random sizes up to 60 × 60 with any number of balls), mutated
    descriptions, the check of every set of marks against every layout of
    a 3 × 2 box, random play scripts (clicks, arrow and select keys, raw
    moves and junk, on descriptions with any balls, some in one place) with
    frames of the highlighted laser and the flash, winning by mouse and by
    keyboard after a failed check, undo and redo through both mid-ends, its
    corpus, palette parity and upstream's `blackbox.sav` through
    `fuzzpuzz`. Palette: C's twelve colours, plus `cursor_square` and
    `cursor_ball`, which C draws in the cursor's colour, and `cross`, which
    it draws in the colour of every other mistake (decided 2026-12-25: in
    C's colours the cursor was hard to see on the grey squares in Light and
    Dark, and the cross was weak on Dark's light balls). Light and Dark
    also set their own `ball`, `button` and `text_fired`: Dark's mirroring
    would turn both greens nearly black.
    Canvas snapshots in Classic, Light and Dark, with every kind of laser,
    marked and locked squares, the cursor on each kind of square, a failed
    check, what giving up shows and both flash frames.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - A failed check shows one laser, picked by a random number seeded with
      the bytes of C's grid. The port builds the same bytes (little-endian,
      as on every system C runs on here).
    - Parameters may allow more balls than the arena has squares. If C
      draws such a number it looks for free squares forever, and from 2^28
      possible numbers it asserts. The port fills the arena instead.
    - C highlights the laser fired last even if its shot is undone, and
      writes a ringed 0 there while the mouse button is held or, after a
      shot from the keyboard, for 0.2 seconds. The port does the same.
    - The game is lost, not just over, once the balls are shown and the
      marks are wrong, so Solve loses it unless every ball is marked.

  - Netslide (`netslide`): matches C for presets, parameter strings, the
    Custom dialog through both mid-ends, descriptions and solutions
    (presets over 200 seeds; random sizes up to 12 × 12 with and without
    wrapping, barriers and shuffling moves), mutated descriptions, random
    play scripts (clicks on and around the arrows, arrow and select keys,
    raw slides by any distance, solutions and junk, on generated and on
    arbitrary descriptions) with every animation and flash frame, winning
    by a click, frames in the middle of slides, undos and redos and after
    Solve through both mid-ends, its corpus, palette parity and upstream's
    `netslide.sav` through `fuzzpuzz`. The helpers that walk a cursor round
    a grid's border (`misc::border_*`) match C on every grid up to 6 × 6.
    Palette: C's nine colours, plus `cursor_arrow`, which C draws in the
    colour of powered wires, and `powered_outline`, `barrier_outline`,
    `box_outline` and `centre`, which it draws in the colour of unpowered
    ones (decided 2026-12-25: in C's colours Dark had nearly black powered
    endpoints and cursor, and powered and unpowered wires looked alike).
    Light and Dark set their own `powered`, `endpoint`, `barrier` and
    outlines. Canvas snapshots in Classic, Light and Dark, with the cursor,
    a column partway through its slide and a flash frame.
    Graphics (decided 2026-12-25): C draws every line one pixel wide, too
    thin in a large window. Above 48 pixels a tile, the lines between
    tiles, wires, barriers and outlines get wider by the formula of C's
    Net: 7-pixel wires instead of 3 at 96 pixels. Up to 48 the draw traces
    equal C's; above, canvas snapshots at 96 and 144 pixels cover the
    drawing, and the picture's size and what clicks do still match C.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - A barrier probability of `nan` passes C's checks. C then converts it
      to an integer, which is undefined, and may assert. The port makes no
      barriers.
    - C reads a hexadecimal barrier probability (`3x3b0x1`), which
      `parse::atof` reads as 0.
    - C accepts slides of the centre's row or column, and by several
      squares, which only a hand-edited file holds. A slide by a divisor of
      the line's length repeats some tiles and loses others, and the port
      does the same.
    - Damaged solution data in a save file makes C assert on Solve. The port
      answers that the solution isn't known.

  - Cube (`cube`): matches C for presets, parameter strings and size
    limits, the Custom dialog through both mid-ends, descriptions (presets
    over 500 seeds; random grids of every solid with sides up to 25),
    mutated descriptions, random play scripts (cursor keys, keypad digits,
    clicks and raw moves, on generated and on arbitrary descriptions) with
    frames all through every roll, winning and rolling on after it, frames
    in the middle of rolls, undos and redos through both mid-ends, its
    corpus, palette parity and upstream's `cube.sav` through `fuzzpuzz`.
    Palette: C's three colours, plus `face`, `blue_face` and `edge` for the
    solid, which C draws in the colours of the grid (decided 2026-12-25: it
    was hard to make out in every theme). The grid's lines take the `grid`
    role, and Light and Dark set their own blues and faces. Canvas snapshots
    of all four solids in Classic, Light and Dark, with the cube partway
    through a roll.
    Graphics (decided 2026-12-25): C draws every line one pixel wide. Above
    48 pixels a square, the grid's lines and the solid's edges get wider by
    the formula of C's Net. Up to 48 the draw traces equal C's; above,
    canvas snapshots at 96 and 144 pixels cover the drawing, and the
    picture's size and what clicks do still match C.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - C walks the whole grid to validate its size, up to 2^31 squares. The
      port stops as soon as there is room for every blue face.
    - C's area overflows for a few triangle grids that pass its size check
      (`i46339x1`). The port rejects them as too large.
    - On a grid so large that `f32` can't tell neighbouring squares apart,
      C asserts. The port refuses the move.
    - C leaves half of the starting position's roll uninitialised
      (`spkey[1]`, `sgkey[1]`). Nothing draws a roll into that position, so
      it doesn't show; the port has no roll there.

  - Inertia (`inertia`): matches C for presets, parameter strings, the
    Custom dialog through both mid-ends, descriptions (presets over 200
    seeds, random sizes up to 16 × 16, and grids on which the generator
    loosens its rules), mutated descriptions, the solver's route on
    generated and arbitrary grids up to 20 × 20, random play scripts (cursor
    keys, keypad digits, clicks, solutions and raw moves), following a route
    and leaving it on the way, frames in the middle of moves, deaths, wins,
    undos and redos through both mid-ends, its corpus, palette parity and
    upstream's `inertia.sav` through `fuzzpuzz`.
    Palette: C's ten colours, plus `grid`, `stop`, `glint`, `won_flash` and
    `dead_flash`, which C draws in the colours of walls, outlines and the
    dead ball (decided 2026-12-25: walls were almost invisible in Light and
    Dark). Walls and outlines are game colours instead of roles, so that
    themes extending Light and Dark inherit theirs. Canvas snapshots in
    Classic, Light and Dark with a solution's arrow, a move, a death and
    both flashes.
    Graphics (decided 2026-12-25): C draws every line one pixel wide. Above
    48 pixels a square, the grid's lines, stop circles and outlines get
    wider by the formula of C's Net. Up to 48 the draw traces equal C's;
    above, canvas snapshots at 64 and 128 pixels cover the drawing, and the
    picture's size and what clicks do still match C.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - C accepts any characters as the moves of a solution in a save file,
      and may assert when the player follows them. The port accepts only
      the digits 0 to 7.
    - C's solver can overflow `int` on grids with more than 46,340 places to
      stop or collect a gem, from about 200 × 200. The port doesn't.
    - Long thin grids almost never pass the generator's checks: 2x100 takes
      minutes, in C as in the port.

  Every game of Phase 4a is ported. Play tests on Windows are still to do
  for the games marked so above.

- **Phase 4b: in progress** (the union-find family, by the same recipe):
  - Net (`net`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and solutions (presets over
    200 seeds; random sizes up to 12 × 12 with and without wrapping,
    barriers and a unique solution), mutated descriptions, the solver on
    generated and arbitrary grids, random play scripts (clicks, arrows with
    Shift and Ctrl, letter keys, jumbling, solutions, raw moves and junk),
    winning by a click, frames in the middle of turns, undos and redos and
    after Solve through both mid-ends, damaged UI strings, its corpus,
    palette parity and upstream's `net.sav` through `fuzzpuzz`.
    The network generator, barriers and description format, which C has in
    both `net.c` and `netslide.c`, are shared in `network.rs`.
    Palette: C's eight colours, plus `powered_outline`, `error_outline`,
    `barrier_outline`, `box_outline`, `source`, `cursor` and
    `cursor_locked`, which C draws in the colours of unpowered wires and
    tiles (decided 2026-12-26: in Dark, powered wires had white outlines and
    the cursor was almost invisible). Canvas snapshots in Classic, Light and
    Dark at 32 and 147 pixels a tile, with barriers, locked tiles, wires with
    errors, the cursor on both kinds of tile and a tile partway through its
    turn.
    Graphics (decided 2026-12-26): C widens every line with the tile, but
    wires stay thin next to large tiles. Above 48 pixels a tile they are
    wider here, 15 pixels instead of 11 at 140 pixels, and so are the
    outlines of boxes. Barriers and the lines between tiles keep C's widths.
    Up to 48 the draw traces equal C's; above, the canvas snapshots cover the
    drawing, and the picture's size and what clicks do still match C.
    The J key's random numbers come from the mid-end's seed (decided
    2026-12-26, `Game::seed_ui` in the decision log).
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - C hangs on many grids two tiles wide or high, such as `2x5#2`. A tile
      there can have the same neighbour on two sides, which makes
      `findloop_run` follow its list of tiles in a circle. The port
      generates, draws and solves these grids; the parity tests leave out
      those that C may not finish.
    - Damaged solution data in a save file makes C assert on Solve. The port
      uses its solver instead.
    - The cursor's reported position ignores scrolling, as in C.
  - Slant (`slant`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and solutions (presets over
    15 seeds; random sizes up to 10 × 10 in both difficulties), mutated
    descriptions, the solver on generated puzzles with some clues changed
    and on arbitrary clues, random play scripts (clicks, arrows and selects
    with modifiers, `\`, `/` and backspace, solutions, raw moves and junk),
    winning by clicks, both preferences through both mid-ends, its corpus,
    palette parity and upstream's `slant.sav` through `fuzzpuzz`.
    The solver's reasoning (C's `slantsolver -v`) goes to a `SolverLog`.
    Its text isn't compared with C's yet.
    Palette: C's nine colours. None does two jobs that clash, so none is
    split (decided 2026-12-26). Faded lines take 0.3 of the ink instead of
    C's 0.2, which is darker than the grid in Dark, and the cursor's square
    is blue in Light and Dark, where C's white would hardly show or hide the
    light lines; Classic keeps C's colours. Canvas snapshots in
    Classic, Light and Dark at 32 and 128 pixels a tile, with a loop, wrong
    clues, faded lines and the cursor, and the flash at 32.
    Graphics (decided 2026-12-26): above 48 pixels a tile, the grid's
    lines and the circles get wider with the tile, and the lines in the
    squares take a 13th of it, as wide as C's look at 32. With "Fade
    grounded components" on, the ends of faded lines are faded too; C leaves
    a dark pixel or two there. Otherwise the draw traces equal C's up to 48.
    The picture's size and what clicks do match C at every size.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - If the solution in a damaged save file is too short, C reads past its
      end on Solve. The port uses its solver instead.
  - Range (`range`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions (presets over 100 seeds;
    random sizes up to 12 × 12, including grids one square wide), mutated
    descriptions, the solver on generated puzzles with some clues changed
    and on arbitrary clues, random play scripts (clicks, arrows and selects
    with modifiers, hints, solutions, raw moves and junk), winning by clicks
    and by hints, the preference through both mid-ends, its corpus, palette
    parity and upstream's `range.sav` through `fuzzpuzz`.
    Palette: C's four colours, plus `black`, `ink`, `dot`, `flash`,
    `cursor_black` and `cursor_error`, which C draws in the colours of the
    grid, the cursor and errors (decided 2026-12-26: in Light and Dark,
    numbers and black squares were as grey as the grid, and the cursor didn't
    show on black squares, which is still so in Classic). Canvas snapshots in
    Classic, Light and Dark at 32 and 128 pixels a tile, with errors of every
    kind and the cursor on every kind of square, and the flash at 32.
    Graphics (decided 2026-12-26): above 48 pixels a tile, the grid's lines
    and the outlines of errors get wider by the formula of C's Net. Up to 48
    the draw traces equal C's; above, the canvas snapshots cover the drawing,
    and the picture's size and what clicks do still match C.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - C's solver has a fourth technique, to guess a square and look for a
      contradiction. Nothing in C reports one, so guessing never changes the
      result, but it takes time exponential in the number of squares left:
      Solve hangs on a typed-in puzzle with few clues. The port leaves
      guessing out. The parity tests leave out what C may not finish.
    - So Solve never says that a puzzle has no solution or several. It
      colours what it can, as in C, and the puzzle counts as solved.
    - C writes past the end of two arrays when it looks for a hint and every
      square is black. The port finds none.
  - Filling (`filling`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions (presets over 40 seeds;
    random sizes up to 11 × 11), mutated descriptions, the solver on
    generated puzzles with some clues changed and on arbitrary clues, random
    play scripts (clicks, drags, digits, the cursor keys, solutions, raw
    moves and junk), winning by clicks and by keys, its corpus, palette
    parity and upstream's `filling.sav` through `fuzzpuzz`. It has no
    preferences. The solver's reasoning goes to a `SolverLog`, with the text
    of C's `fillingsolver --verbose`; compared by hand on 84 puzzles, it was
    the same.
    Palette: C's seven colours, plus `clue` and `border`, which C draws in the
    colour of the grid. In Light and Dark, the clues were as grey as the
    grid's lines and fainter than the player's own numbers (decided
    2026-12-26). The frame and the borders between regions first kept the
    grid's colour, but in Dark their width didn't set them apart enough; now
    they have the `ink` role, as Palisade's walls do (decided 2026-12-27).
    They cover the thin line they are drawn along, which C draws them beside;
    in Classic the picture is the same. Canvas snapshots in Classic, Light
    and Dark at 32 and 128 pixels a tile, with finished, selected and wrong
    squares under the cursor, and the flash at 32.
    Graphics (decided 2026-12-26): above 48 pixels a tile, the grid's
    lines and the cursor's outline get wider by the formula of C's
    Net. Up to 48 the draw traces equal C's, but for the line under the
    borders; above, the canvas snapshots cover the drawing, and the picture's
    size and what clicks do still match C.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - Solve never fails, as in C: if the solver is stuck it fills in what it
      found, and if the clues contradict each other its solution breaks the
      rules.
    - C's solver stops at an assertion if two ones touch, in the clues or in
      its own solution. The port goes on. The parity tests leave these
      puzzles out.
    - C can't read puzzles at least 80 squares wide or high, not even its
      own: the largest clue it allows overflows a `char`. The port reads
      them.
    - C reads a null pointer if a front end asks what Space does before any
      square was selected. The port says "Select".
  - Signpost (`signpost`): matches C for presets, parameter strings, the
    Custom dialog through both mid-ends, descriptions (presets and random
    sizes), mutated descriptions, the solver on arbitrary numbers and arrows,
    random play scripts (drags with every button and with the keyboard,
    unlinking, hints, solutions, raw moves and junk), winning forwards,
    backwards and by keys, the preference and both completion flashes through
    both mid-ends, its corpus, palette parity and upstream's `signpost.sav`
    through `fuzzpuzz`.
    Palette: C's 76 colours (decided 2026-12-26: the arrows, the star, the
    dots and the dragged arrow keep sharing one). The 49 mixed from the
    chains' colours use a dark theme's own colours instead of mirroring the
    light theme's: mirrored, they wouldn't match the squares they are drawn
    on. Light and Dark have chain colours of their own, on which a lint test
    checks the contrast of text and of the cursor.
    Graphics (decided 2026-12-26): above 48 pixels a tile, the grid's lines
    and the cursor's corners get wider by the formula of C's Net. Up to 48
    the draw traces equal C's; above, the canvas snapshots cover the
    drawing, and the picture's size and what clicks and drags do still match
    C.
    Played in the desktop app on macOS (real window, computer use);
    Windows is still to do.

    Notes, found on the way:
    - C's text format uses the height as the width. For a grid that isn't
      square it is wrong, and if the grid is higher than wide C writes outside
      its buffer. The port writes every column. The parity tests leave these
      texts out.
    - C's assertion fails if a second mouse button is pressed during a drag.
      The port starts a new drag.
    - C doesn't forget the square of the last number when its link is removed.
      In a typed-in puzzle that doesn't give the last number, the link comes
      back at once. The port does the same.
  - Palisade (`palisade`): matches C for presets, parameter strings, the
    Custom dialog through both mid-ends, descriptions and aux data (presets
    over 40 seeds; random sizes up to 8 × 8), mutated descriptions, the
    solver on generated and on arbitrary clues, random play scripts (clicks,
    the cursor keys with modifiers, parts of the solution, raw moves and
    junk), winning by clicks and by keys, both preferences through both
    mid-ends, its corpus, palette parity and upstream's `palisade.sav`
    through `fuzzpuzz`.
    Palette: C's six colours, plus `clue` and `cursor`, which C draws in the
    colour of the walls (decided 2026-12-26). The dots where edges meet keep
    the walls' colour, as they are the walls' ends: in another colour they
    would cut every wall in pieces. Canvas snapshots in Classic, Light and
    Dark at 48 and 143 pixels a tile, with walls, marks and mistakes, and the
    cursor on a square, an edge and a corner and moving by whole squares; the
    flash at 48.
    Graphics (decided 2026-12-26): above 48 pixels a tile, the cursor's lines
    get wider by the formula of C's Net. Up to 48 the draw traces equal C's;
    above, the canvas snapshots cover the drawing, and the picture's size,
    the cursor's location and what clicks do still match C.
    Played in the desktop app on macOS (real window, computer use; right
    clicks by hand); Windows is still to do.

    Notes, found on the way:
    - A click hides the keyboard cursor but moves it to the clicked edge, so
      the next arrow key starts there. A click on the grid's border moves it
      too, and leaves it shown. The port does the same.
    - A move from a file can put a wall and a mark on one edge. Clicks and
      keys then do nothing there, in C and in the port.
    - C reads any characters in a solution from a file. The port refuses
      those that C never writes.
  - Map (`map`): matches C for presets, parameter strings, the Custom dialog
    through both mid-ends, descriptions and aux data (presets over 16 seeds,
    and once over 40, which takes half a minute; random sizes up to 10 × 10,
    without the difficulties that C may never finish generating, see the
    notes), mutated descriptions, the solver on arbitrary maps
    and clues, random play scripts (drags with both buttons, the cursor keys
    with modifiers, parts of the solution, raw moves and junk), winning by
    drags and by keys, the three preferences through both mid-ends, its
    corpus, palette parity and upstream's `map.sav` through `fuzzpuzz`. The
    solver's log was compared with C's `mapsolver -v` by hand: equal for 540
    puzzles.
    Palette: C's eight colours, plus five (decided 2026-12-26). C draws the
    borders, the numbers and the outlines of the cursor and of errors in one
    colour. Here `number`, `cursor` and `grid` are for regions without a
    colour, and `coloured_number`, `coloured_cursor` and `coloured_grid` for
    the others. A border has the colour that suits the square it is drawn
    with, to its right or below: asking its neighbour too would redraw more
    squares than C. `grid` and `error` are Map's own instead of roles, so
    that themes built on Dark inherit what suits its regions. Canvas
    snapshots in Classic, Light and Dark at 20 and 60 pixels a tile, with
    errors on every colour, marks, both kinds of drag and the cursor; the
    start at 150 in Classic.
    Graphics (decided 2026-12-26): above 48 pixels a tile, the borders and
    the outlines of the cursor and of errors get wider by the formula of C's
    Net. Up to 48 the draw traces equal C's; above, the canvas snapshots
    cover the drawing, and the picture's size, the cursor's location and what
    drags do still match C.
    Played in the desktop app on macOS (real window, computer use; drags
    with the right button by hand); Windows is still to do.

    Notes, found on the way:
    - The generator repeats until a puzzle needs the difficulty asked for.
      It only settles for less with fewer than 9 regions, or with more than
      two thirds of the squares. For other small maps that can take forever,
      in C and in the port: 9 or 10 regions at Hard or Unreasonable, more on
      narrow maps, and maps two squares wide at any difficulty but Easy. In
      the app, Cancel gives up, but the thread runs on.
    - C's assertion fails in Solve if a move from a file changed a region
      whose colour is given. The port gives it the right colour again.
    - Large marks reach over the edge of their square and are cut off there,
      as in C.
  - Bridges (`bridges`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and aux data (presets over 40
    seeds; random sizes up to 9 × 9, without the settings that C may never
    finish generating, see the notes), mutated descriptions, the solver on
    generated puzzles and on arbitrary islands and clues, random play scripts
    (drags with both buttons, the cursor keys with modifiers, digits, hints,
    parts of the solution, raw moves and junk), winning by drags and by keys,
    the preference through both mid-ends, its corpus, palette parity and
    upstream's `bridges.sav` through `fuzzpuzz`. Canvas snapshots in Classic,
    Light and Dark at 24 and 72 pixels a tile, with one to four bridges, locks,
    errors, crosses, places for bridges, a drag, the cursor and the flash.
    Palette: C's ten colours, plus four (decided 2026-12-27). C draws crosses
    and numbers in the colour of the bridges. Here crosses have `cross`, and
    numbers `number`, `locked_number` or `cursor_number`, by what they are
    drawn on. Light and Dark have their own `flash`, as neither shows C's
    colour for it (`highlight`) on the background.
    Graphics (decided 2026-12-27): above 48 pixels a tile, crosses are a 24th
    of the tile wide. Nothing else differs from C, so the draw traces are
    compared at every size, with the crosses' lines made thin again.
    Played in the desktop app on macOS (real window, computer use; drags with
    the right button by hand); Windows is still to do.

    Notes, found on the way:
    - The generator repeats until a puzzle needs the difficulty asked for. At
      Medium with one bridge at most and loops allowed, no puzzle does, and it
      never ends, in C and in the port. At Hard with one bridge at most and no
      loops it is slow.
    - In C, Ctrl or Shift with an arrow key at the edge of the grid, during a
      drag with the mouse, keeps the island where that drag went. The release
      then makes a move between islands that aren't in line, and C aborts. The
      port forgets that island.
    - With loops not allowed, squares stay marked as wrong until no loop is
      left, even if another move fixed them.
  - Dominosa (`dominosa`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and aux data (presets over 24
    seeds; random sizes up to 12, Hard and Extreme up to 5), mutated
    descriptions, the solver on generated puzzles and on numbers in any order,
    random play scripts (clicks with both buttons, the cursor keys with
    modifiers, digits, parts of the solution, raw moves and junk), winning by
    clicks and by keys, its corpus, palette parity and upstream's
    `dominosa.sav` through `fuzzpuzz`. A script, not in the repo, found the
    solver's log equal to `dominosasolver -v` on 11,024 puzzles. Canvas
    snapshots in Classic, Light and Dark at 32 and 96 pixels a tile, with
    repeated dominoes, lines, both highlighted numbers and the cursor.
    Palette: C's eight colours, plus four (decided 2026-12-27). C draws the
    highlighted numbers in the same two colours on the background and on
    dominoes, and the cursor in the colour of the numbers. Here highlights on
    dominoes have `domino_highlight1` and `domino_highlight2`, and the cursor
    `cursor` or, on dominoes, `domino_cursor`. In Light and Dark the highlights
    are orange and blue, not C's red and green, to differ from the red of
    repeated dominoes.
    Graphics (decided 2026-12-27): above 48 pixels a tile, the lines between
    squares and the cursor's corners get wider with the tile, by the formula of
    Map's borders. The draw traces are compared at every size, with these made
    thin again.
    Played in the desktop app on macOS (real window, computer use; right clicks
    by hand); Windows is still to do.

    Notes, found on the way:
    - From 15 up, each number is in more than 16 squares, which the rule that
      makes a puzzle Hard skips. The generator then never ends at Hard, in C
      and in the port.
    - If a typed-in puzzle has no two adjacent squares with its highest number,
      an assertion in C's solver can fail. The port shows what it finds.
    - A raw move can lay a domino from the end of a row to the start of the
      next, as in C.
  - Galaxies (`galaxies`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and aux data (presets over 40
    seeds, 10 for 15 × 15; random sizes up to 12 × 12), mutated descriptions, the
    solver on generated puzzles, some with a dot moved, added or left out, and on
    arbitrary ones with dots of both colours, random play scripts (clicks, drags
    of arrows, the cursor keys, H, parts of the solution, raw moves and junk),
    what a click or drag at each pixel does at 14 tile sizes, winning by clicks
    and by keys, its corpus, palette parity and upstream's `galaxies.sav` through
    `fuzzpuzz`. A script, not in the repo, found the solver's log equal to
    `galaxiessolver` on 908 puzzles. Canvas snapshots in Classic, Light and Dark
    at 32 and 128 pixels a tile, with finished regions and dots of both colours,
    arrows, one being dragged, and the cursor on a black region, a black and a
    white dot, an edge and an arrow.
    Palette: C's nine colours, plus five (decided 2026-12-28). C also uses the
    black dots' colour for the outline of every dot and the grid lines in black
    regions, and one cursor colour on every background, which hides whether the
    dot under it is white or black. Here they have `dot_outline`,
    `black_region_grid`, `black_region_cursor`, `white_dot_cursor` and
    `black_dot_cursor`. In Light, black regions are light enough for lines and
    arrows to have a contrast of 4 and their grid lines 3, and the other grid
    lines are dark enough to have 3 on white regions. A lint test checks this in
    Light and Dark.
    Graphics (decided 2026-12-28): at every size, arrows and the cursor's outline
    are as wide as the player's lines, where C's are one pixel wide. Above 48
    pixels a tile, grid lines and the outlines of dots get wider with the tile.
    The draw traces are compared at every size, with these made thin again.
    Played in the desktop app on macOS (real window, computer use; drags with
    the right button by hand); Windows is still to do.

    Notes, found on the way:
    - Like C, the generator tries again until a puzzle has the wanted difficulty,
      without a limit. For 3 × 3 Unreasonable it found none in 20 seconds; 3 × 4
      and larger sizes work.
    - H puts arrows beside every dot. If they are all there already, it still
      makes a move that undo takes back, as in C.
    - Arrows are only notes: lines alone decide whether the puzzle is solved.
      Solve draws the lines and takes the arrows away, as in C.
    - A save file can lock a dot's arrows, though no key does. In C, H or a new
      arrow to that dot then makes an assertion fail. In the port they do nothing.
    - Aux data that isn't a valid move, as in a damaged save file, makes C's Solve
      read through a null pointer. The port solves the puzzle without it.
    - Upstream's `galaxies.sav` has `dh`, from an older list of difficulties. Both
      read it as Normal and write `dn`.
  - Light Up (`lightup`): matches C for presets, parameter strings, the Custom
    dialog and the preference through both mid-ends, descriptions (presets over
    40 seeds, 10 for 14 × 14; random sizes, symmetries and difficulties), mutated
    descriptions, the solver on generated puzzles, some with a number changed, on arbitrary
    ones and from the middle of a game, random play scripts (clicks with a mouse
    and a stylus, the cursor keys with modifiers, letters, parts of the solution,
    raw moves and junk), winning by clicks and by keys, its corpus, palette
    parity and upstream's `lightup.sav` through `fuzzpuzz`. A script, not in the
    repo, found the solver's log equal to `lightupsolver -v -v` on 900 puzzles.
    Canvas snapshots in Classic, Light and Dark at 32 and 128 pixels a tile, with
    lights, wrong lights and numbers, spots and the cursor on every kind of
    square; the flash at 32.
    Palette: C's seven colours, plus eight (decided 2026-12-29). C draws the
    outline of lights and the spots in the colour of black squares, the numbers
    in that of lights, wrong numbers in that of wrong lights, the flash in that
    of the grid, and the cursor in one colour on every square. Here they have
    `light_outline`, `mark` or, on lit squares, `lit_mark`, `clue`,
    `error_clue`, `flash`, and `lit_cursor` and `black_cursor` beside `cursor`. A
    lint test checks the contrast in Light and Dark.
    Graphics (decided 2026-12-29): above 48 pixels a tile, the grid's lines get
    wider by the formula of C's Net, and the outlines of lights and of the cursor
    are a 32nd of the tile wide.
    Played in the desktop app on macOS (real window, computer use); Windows is
    still to do.

    Notes, found on the way:
    - In small or dense grids there are no Tricky or Hard puzzles. The generator
      then never ends, in C and in the port.
      At usual sizes this happens to about one Hard puzzle in 18,000. The random
      tests use seeds for which it doesn't. In the app, New Game can be cancelled.
    - A rule of C's solver reads outside its array if every square it looks at
      sees as many others as there can be. The port takes the smallest there.
    - In C, Enter, Space or `i` with a hidden cursor makes it visible but reports
      that nothing happened, so it only appears with the next key. The port shows
      it at once (decided 2026-12-29).
  - Magnets (`magnets`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and aux data (presets over 40
    seeds; random sizes up to 9 × 9), mutated descriptions, the solver on
    generated puzzles, some with numbers changed or left out, on arbitrary ones,
    and with magnets already there, random play scripts (clicks on dominoes and
    numbers, the cursor keys, parts of the solution, raw moves and junk),
    winning by clicks and by keys, its corpus, palette parity and upstream's
    `magnets.sav` through `fuzzpuzz`. A script, not in the repo, found the
    solver's log equal to `magnetssolver` on 1,500 puzzles. Canvas
    snapshots in Classic, Light and Dark at 32 and 96 pixels a tile, with every
    kind of domino, equal ends that touch, numbers ticked off and wrong, and the
    cursor on each; the flash at 32.
    Palette: C's eleven colours, plus five (decided 2026-12-28). C draws the
    signs on dominoes in the background's colour, those of equal ends that touch
    in the red of wrong numbers, which hardly shows on the red ends, and
    everything at the cursor in the same colours as elsewhere. Here they have
    `symbol`, `error_symbol`, `cursor_symbol`, `cursor_error_symbol` and
    `cursor_mark`. In Dark the negative ends are blue, as black doesn't show on
    the background. A lint test checks the contrast in Light and Dark.
    Graphics (decided 2026-12-28), at every size: the crosses on neutral dominoes
    are as thick as the signs on magnets, where C's are one pixel wide. The draw
    traces are compared at every size, with these made thin again.
    Played in the desktop app on macOS (real window, computer use; right clicks
    by hand); Windows is still to do.

    Notes, found on the way:
    - One of the Tricky rules counts the dominoes that can have a negative end
      without starting again from 0 after the positive ends, so it finds less
      than it could. The port does the same, as it decides which puzzles are
      Tricky.
    - A square without a domino has the key label `?`, though the key does
      nothing there, and the keyboard cursor doesn't show on it, as in C (kept
      by decision, 2026-12-28).
    - A solved game stays solved when its magnets are taken away, as in C.
  - Pattern (`pattern`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and aux data (presets over 40
    seeds, 10 from 25 × 25 up; random sizes up to 16 × 16), mutated
    descriptions, the solver on generated puzzles, some with a number changed or
    squares given, on arbitrary ones and on lines of 230 to 320 squares, random
    play scripts (clicks and drags with a mouse and a stylus, the cursor keys
    with modifiers, parts of the solution, raw moves and junk), winning by clicks
    and by keys, its corpus, palette parity and upstream's `pattern.sav` through
    `fuzzpuzz`. A script, not in the repo, found the solver's log equal to
    `patternsolver -v` on 667 puzzles. Canvas snapshots in Classic, Light and
    Dark at 24 and 96 pixels a tile, with squares of every kind, a wrong line and
    the cursor on each kind; a drag and the flash at 24.
    Palette: C's nine colours, plus two (decided 2026-12-29). C has one cursor
    colour for all squares. Here it is `empty_cursor` on white and `full_cursor`
    on black ones, and `cursor` on those without a colour. In Light and Dark the
    cursor and the numbers of its lines are blue, not C's red and grey, as wrong
    numbers are red. Black squares are dark in Dark too, unlike in the games with
    the role `filled`, so `full` is Pattern's own colour (decided 2026-12-29). A
    lint test checks the contrast in Light and Dark.
    Graphics (decided 2026-12-29): above 48 pixels a tile, the grid's lines get
    wider by the formula of C's Net, and the cursor's outline is a 20th of the
    tile wide.
    Played in the desktop app on macOS (real window, computer use; not tried there:
    drags with the right button, and the arrow keys with Ctrl, which macOS keeps
    for itself); Windows is still to do.

    Notes, found on the way:
    - The generator works with `f32` numbers from an average of up to nine
      squares and a sort, which give the same on every machine.
    - C's solver counts places in a line in bytes, which wrap round in lines of
      more than 256 squares. The port does the same, as this decides which
      puzzles it can solve.
    - The solver doesn't use the white squares that a typed-in puzzle can give,
      so Solve can fail on a puzzle that needs them, as in C.
  - Rectangles (`rect`): matches C for presets, parameter strings, how the
    expansion factor is read and written (any finite `float`), the Custom dialog
    through both mid-ends, descriptions and aux data (presets over 40 seeds, 10
    from 15 × 15 up; random sizes up to 14 × 14 with and without an expansion
    factor and one solution), mutated descriptions, the solver on generated
    puzzles, some with a number changed, and on arbitrary ones, random play
    scripts (clicks and drags with both buttons, the cursor keys, Escape, parts
    of the solution, raw moves and junk), what a click or drag at each pixel does
    at 15 tile sizes, winning by drags and by keys, its corpus, palette parity
    and upstream's `rect.sav` through `fuzzpuzz`. Canvas snapshots in Classic,
    Light and Dark at 24 and 96 pixels a tile, with finished rectangles, one
    being drawn and one being cleared, and the cursor on an unfinished and on a
    finished square.
    Palette: C's eight colours, plus `correct_cursor` (decided 2026-12-28). C
    fills the square under the cursor with one colour, which hides whether it is
    in a finished rectangle. The frame shares the colour of the player's lines,
    as they join, and the numbers have one colour, which a lint test checks on
    all four fills in Light and Dark. `grid` is Rectangles' own instead of the
    role, whose grey hardly shows on finished rectangles.
    Graphics (decided 2026-12-28): C's lines are always three pixels wide, an
    eighth of the tile at its normal 24. From 32 pixels a tile on, they stay
    about an eighth of the tile wide. The grid's lines get wider above 48 by the
    formula of C's Net. The draw traces are compared at every size, with the
    lines made thin again.
    Played in the desktop app on macOS (real window, computer use; the right
    button by hand; the completion flash was too short for a screenshot);
    Windows is still to do.

    Notes, found on the way:
    - A grid one square wide or high with an expansion factor makes C run out of
      memory. In the port the factor then only counts for the grid's length.
    - In C, an assertion fails if a mouse button is pressed outside the grid, a
      rectangle started with the keyboard, and the button let go. In the port,
      letting go does nothing then.
    - Solve on a typed-in puzzle without any numbers makes C read through a null
      pointer. The port draws no lines. The parity tests leave these out.
    - If the window changes size while a single unfinished square is
      outlined for clearing, C leaves that square black. The port draws it.
    - Solve doesn't win the game, but the next move does if it leaves the
      solution as it is, as in C.
  - Tents (`tents`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions and aux data (presets over 40
    seeds; random sizes up to 12 × 12), mutated descriptions, the solver on
    generated puzzles, some with a number changed, and on arbitrary ones,
    random play scripts (clicks and drags with a mouse and a stylus, the cursor
    keys with modifiers, letters, parts of the solution, raw moves and junk),
    winning by clicks and by keys, its corpus, palette parity and upstream's
    `tents.sav` through `fuzzpuzz`. A script, not in the repo, found the
    solver's log equal to `tentssolver -v` on 1,500 puzzles. Canvas snapshots
    in Classic, Light and Dark at 32 and 96 pixels a tile, with every kind of
    mistake and the cursor on an empty square, on grass and on a tent; a drag
    and the flash at 32.
    Palette: C's nine colours, plus five (decided 2026-12-28). C draws the
    numbers, the cursor and the outline of warnings in the colour of the grid,
    and wrong numbers in the red of trees and tents. Here they have `clue`,
    `cursor` or, on grass, `grass_cursor`, `error_outline` and `error_clue`.
    `grid` is Tents' own instead of the role, whose grey hardly shows between
    squares with grass. A lint test checks the contrast of all of them in Light
    and Dark.
    Graphics (decided 2026-12-28): C draws the grid's lines again on each
    redraw, across the warnings where tents touch; here they are drawn once.
    Above 48 pixels a tile the lines get wider by the formula of C's Net, and
    the outlines of the cursor and of warnings are a 32nd of the tile wide. Up
    to 48 the draw traces equal C's but for the lines drawn again and the area
    updated with each square, which leaves out part of the warnings in C.
    Played in the desktop app on macOS (real window, computer use; the right
    button by hand); Windows is still to do.

    Notes, found on the way:
    - A typed-in puzzle can end with `z`, for 25 empty squares, instead of a
      letter that puts a tree after the last square. C accepts it, and then an
      assertion fails. The port starts the game.
    - A solved game stays solved when its tents are taken away, as in C.
  - Towers (`towers`): matches C for presets, parameter strings, the Custom
    dialog and the preferences through both mid-ends, descriptions and solutions
    (presets over 40 seeds; random ones up to 6 × 6; some up to 9 × 9), mutated
    descriptions, the solver on generated puzzles, some with a number changed or
    taken away, and on arbitrary ones, random play scripts (clicks on squares,
    leaning towers and numbers, all keys, parts of the solution, raw moves and
    junk), winning by typing and by the cursor keys, its corpus, palette parity
    and upstream's `towers.sav` through `fuzzpuzz`. A script, not in the repo,
    found the solver's log equal to `towerssolver -v` on 100 puzzles at each of
    the four difficulties. Canvas snapshots in Classic, Light and Dark at 48 and
    96 pixels a tile, as towers and as plain digits, with pencil marks, wrong
    heights and numbers, numbers marked as done and both kinds of selected
    square; the flash at 48.
    It is the first port on top of the shared Latin square solver (`latin`).
    Palette: C's seven colours, plus three (decided 2026-12-29). C draws the numbers around
    the grid and the given heights in the colour of the grid's lines, and the
    sides of towers in that of the background. Here they have `clue`, `left_side`
    and `front_side`, so that lines can be softer than digits and towers have
    shaded sides. A lint test checks the contrast in Light and Dark.
    Graphics (decided 2026-12-29): above 48 pixels a tile, lines get wider, a 32nd of the
    tile.
    Played in the desktop app on macOS (real window, computer use), as towers and
    as plain digits; Windows is still to do.

    Notes, found on the way:
    - The variable `TOWERS_2D` works the other way round in C: `n` gives plain
      digits, and `y` towers. The port keeps that.
    - An unknown difficulty letter gives parameters that aren't valid, as in C.
  - Tracks (`tracks`): matches C for presets, parameter strings, the Custom
    dialog through both mid-ends, descriptions (presets over 15 seeds, 4 from
    15 × 10 up; random sizes up to 12 × 12), mutated descriptions, the solver on
    generated puzzles, some with a number or a given square changed, and on
    arbitrary ones, random play scripts (clicks and drags, the cursor keys, parts
    of the solution, raw moves and junk), winning by clicks and by keys, its
    corpus, palette parity and upstream's `tracks.sav` through `fuzzpuzz`. A
    script, not in the repo, found the solver's log equal to `trackssolver -v` on
    300 puzzles at each of the three difficulties. Canvas snapshots in Classic,
    Light and Dark at 33 and 132 pixels a tile, with given, laid and wrong tracks,
    crosses, wrong numbers and the cursor on a square, an edge and a track; the
    four kinds of drag and the flash at 33.
    Palette: C's thirteen colours, plus three (decided 2026-12-29). C draws
    crosses in the colour of the player's rails, and those that a drag changes in
    the colours of the squares that one changes. Here they have `mark`,
    `drag_on_mark` and `drag_off_mark`. A lint test checks the contrast in Light
    and Dark.
    Graphics (decided 2026-12-29): at every size, the cursor's outline is drawn
    above the track, which covers most of it in C. Above 48 pixels a tile it is a
    32nd of the tile wide. The draw traces are compared with the outline put back
    below.
    Played in the desktop app on macOS (real window, computer use; drags with the
    right button weren't tried there); Windows is still to do.

    Notes, found on the way:
    - Its name is Train Tracks, as in C, so themes have it under
      `[game.traintracks]`.
    - A typed-in puzzle can give a track that leaves the grid elsewhere than at A
      and B. If the numbers fit, this wins, and then C follows the track for its
      flash without end. The port stops.
    - A raw move after `S` can lay such a track too. C's Solve then fails an
      assertion; the port solves what it can.
    - A drag that changes nothing still makes a move that undo takes back, as in
      C.
    - Letting go of a button before any press in the grid makes C use a click
      position that was never set. In the port it does nothing.
  - Undead (`undead`): matches C for presets, parameter strings, the Custom
    dialog and the preferences through both mid-ends, descriptions (presets over
    40 seeds, 10 at 7 × 7; random sizes up to 6 × 6), mutated descriptions, the
    solver on generated puzzles, some with a number changed, and on arbitrary
    ones, some with monsters in them, random play scripts (clicks on squares,
    monsters and numbers, all keys, parts of the solution, raw moves and junk),
    winning by typing, by clicks and by the cursor keys, its corpus, palette
    parity and upstream's `undead.sav` through `fuzzpuzz`. Canvas snapshots in
    Classic, Light and Dark at 64 and 128 pixels a tile, with all monsters, pencil
    marks, wrong numbers and numbers marked as done, both kinds of selected
    square, and at 64 the letters and the flash.
    Sorting (decided 2026-12-29): C sorts the paths of sight by how many monsters are on
    them, with the system's `qsort`. It leaves ties in another order on macOS and
    Windows than with glibc, so the same seed gives different puzzles in C too.
    The port keeps ties in their order, as glibc does, and
    `c-oracle/csrc/undead_stable.c` builds C with such a sort for the tests. Game
    IDs with a description are the same everywhere.
    Palette: C's ten colours, plus three (decided 2026-12-29). C draws the outlines of
    monsters and the hair of vampires in the colour of numbers, and eyes and teeth
    in that of the background, so in Dark monsters had light outlines and dark
    eyes. Here they have `outline`, `hair` and `eye`. A lint test checks the
    contrast in Light and Dark.
    Graphics (decided 2026-12-29): above 64 pixels a tile, the grid's lines get wider, a 64th
    of the tile, and the outlines of monsters a 32nd of the monster.
    Played in the desktop app on macOS (real window, computer use); Windows is
    still to do.

    Notes, found on the way:
    - Solve and the generator try all monsters of a path, and Solve at the end
      those of the whole maze. In a typed-in puzzle with few mirrors that takes for
      ever, in C as in the port.
    - A puzzle filled in by Solve isn't marked as solved, as in C, but the next
      move that leaves it right does that.
    - C draws a square again when it turns wrong, though nothing shows there.
  - Untangle (`untangle`): matches C for presets, parameter strings, the Custom
    dialog and the preferences through both mid-ends, descriptions and solutions
    (presets over 100 seeds; random numbers of points up to 60), mutated
    descriptions, Solve with the generator's solution, with a changed one and
    without, random play scripts (drags, the keyboard, raw moves and junk),
    winning by drags and by the keyboard, Solve's animation, its corpus, palette
    parity and upstream's `untangle.sav` through `fuzzpuzz`. Canvas snapshots in
    Classic, Light and Dark at 64 and 128 pixels a tile, with points as circles
    and as numbers, one of them moved or selected with the keyboard, and lines
    that cross; both backgrounds of the flash at 64.
    The circle that the points start in comes from the system's `sin` and `cos`,
    as in C (decided 2026-12-29). macOS rounds the cosine of 120° the other way
    than Linux and Windows, which puts one point a 64th of a square lower with 48,
    54, 81, 84 and some numbers of points from 210. A test pins the circles of 4
    to 1,000 points for each system.
    Palette: C's eleven colours but the first, which it doesn't draw with, plus
    four (decided 2026-12-29). C shows points as numbers in
    the colours of the circles, where the white one that is moved is hard to see
    on the background. Here they have `number`, `dragged_number`, `cursor_number`
    and `neighbour_number`. A lint test checks the contrast in Light and Dark.
    Graphics (decided 2026-12-29): above 64 pixels a tile, points, numbers and lines grow with
    the tile, and so does how close to a point a click has to be. In C they have
    the same few pixels at every size.
    Played in the desktop app on macOS (real window, computer use; points shown
    as numbers weren't tried there); Windows is still to do.

    Notes, found on the way:
    - The oracle was built without `HAVE_STDINT_H`, which upstream's build sets.
      Then Untangle uses its own 64-bit arithmetic, which is wrong where `long` has
      64 bits, and finds the wrong lines crossing. No other game uses it.
    - On Windows C's `long` has 32 bits, too few for how the arrow keys find the
      nearest point in large pictures. The port has 64 everywhere.
    - Only the generator knows a solution, so a typed-in graph has no Solve, as in
      C.
  - Unequal (`unequal`): matches C for presets, parameter strings, the Custom
    dialog and the preference through both mid-ends, descriptions and solutions
    (presets over 15 seeds; random ones up to 5 × 5; some up to 12 × 12), mutated
    descriptions, the solver on generated puzzles, some with a number changed or
    taken away, and on arbitrary ones, random play scripts (clicks on squares, signs
    and bars, all keys, parts of the solution, raw moves and junk; also with more
    than nine numbers), winning by typing and by the cursor keys, its corpus, palette
    parity and upstream's `unequal.sav` through `fuzzpuzz`. A script, not in the
    repo, found the solver's log equal to `unequalsolver` on 60 puzzles at each of
    the five difficulties in both modes. Canvas snapshots in Classic, Light and Dark
    at 32 and 96 pixels a tile, with signs and with bars, wrong numbers, wrong signs
    and bars, a missing bar, some marked as done, pencil marks and both kinds of
    selected square; the flash at 32.
    Palette: C's eight colours, plus one (decided 2026-12-30). C draws the bars of Adjacent mode
    in the colour of the squares' outlines, though they are clues like the signs.
    Here they have `bar`. A lint test checks the contrast in Light and Dark.
    Graphics (decided 2026-12-30): above 32 pixels a tile, outlines get wider, a 32nd of the
    tile, and so do the lines of signs, which in C stay as thin as in a small window.
    Played in the desktop app on macOS (real window, computer use), with signs and
    with bars; Windows is still to do.

    Notes, found on the way:
    - In C a copy of a state forgets that the game was solved. After winning, any
      move that doesn't change a number takes the win back, and the flash can come
      again. The port keeps that.
    - The generator looks at the square with row and column swapped to see how many
      numbers are possible, which only changes which clues it picks. The final check
      leaves out bars along the last row and column. Both are kept, since they decide
      puzzles.
    - After 50 puzzles that are too easy, the generator gives out the last one, so a
      puzzle can be easier than asked for, as in C.

  - Keen (`keen`): matches C for presets, parameter strings, the Custom dialog and
    the preference through both mid-ends, descriptions and solutions (presets over 40
    seeds; random ones up to 6 × 6; some up to 9 × 9; hard ones with products only),
    mutated descriptions, the solver on generated puzzles, some with a clue changed or
    taken away, and on arbitrary blocks, random play scripts (clicks, all keys, parts
    of the solution, raw moves and junk), winning by typing and by the cursor keys, its
    corpus, palette parity and upstream's `keen.sav` through `fuzzpuzz`. A script, not
    in the repo, found the solver's log equal to `keensolver -v` on 604 puzzles, 99 of
    them without a unique solution. Canvas snapshots in Classic, Light and Dark at 48
    and 96 pixels a tile, with wrong numbers and clues, pencil marks and both kinds of
    selected square; the flash and a puzzle with products only at 48.
    Palette: C's six colours, plus two (decided 2026-12-31). C draws the clues and all
    lines in one colour. Here clues have `clue` and the lines around blocks `border`,
    which stands out more than the lines between squares. A lint test checks the
    contrast in Light and Dark.
    Graphics (decided 2026-12-31): from 64 pixels a tile, lines between squares are a
    third as wide as those around blocks, which in C stay one pixel wide; digits are in
    the middle of the square and a little lower, as C's touch long clues; and pencil
    marks don't reach into the lines.
    Played in the desktop app on macOS (real window, computer use), before the lines got
    two colours; 9 × 9 and products only were checked in rendered pictures. Windows is
    still to do.

    Notes, found on the way:
    - With products only, few puzzles are harder than Normal, and the generator looks
      for one until it finds it, as in C. 6 × 6 takes about a third of a second, but
      4 × 4 Unreasonable and 5 × 5 Extreme and Unreasonable, which are no presets, take
      a second or more each.
    - C stores a clue's kind in the top bits of its number, so numbers of 2^29 and more
      change the kind. Only descriptions typed by hand have such numbers. The port keeps
      the two apart, so these puzzles work.
    - C fails an assertion when it draws pencil marks at one pixel a tile. The port
      doesn't.
    - The encoder writes a `z` for 25 joined squares without a line after them, but the
      decoder does that for a `y`. Blocks have at most six squares, so generated puzzles
      have neither. Solo's decoder, for the same format, does it for the `z`.

  - Singles (`singles`): matches C for presets, parameter strings, the Custom dialog and
    the preference through both mid-ends, descriptions (presets over 40 seeds; random
    ones up to 9 × 9; some up to 38 columns), mutated descriptions, the solver on
    generated puzzles, some with a number changed, and on arbitrary numbers, with marks
    there already, random play scripts (clicks, all keys, parts of the solution, raw
    moves and junk), winning by clicks and by the cursor keys, its corpus, palette parity
    and upstream's `singles.sav` through `fuzzpuzz`. A script, not in the repo, found the
    solver's log equal to `singlessolver -v` on 600 puzzles, 217 of them without a
    solution that it finds. Canvas snapshots in Classic, Light and Dark at 32 and 96
    pixels a tile, with every mark right and wrong, the numbers on black squares and the
    cursor on each kind of square; the flash and numbers with two digits at 32.
    Palette: the six of C's colours that it draws with, plus three (decided 2026-12-31).
    C draws black squares, numbers and circles in one colour. Here numbers have `clue`
    and circles `ink`. The cursor has a colour of its own on black squares, where the
    other one would hardly show. A lint test checks the contrast in Light and Dark.
    Graphics (decided 2026-12-31): from 48 pixels a tile, circles and the cursor's
    corners are a 24th of the tile wide, and above 48 the grid's lines get wider too. In
    C they stay one pixel wide.
    Played in the desktop app on macOS (real window, computer use): marks by mouse and
    keyboard, errors, the numbers on black squares, the cursor over the edge and undo.
    Winning, the preference and the Custom dialog were only tested without a window.
    Windows is still to do.

    Notes, found on the way:
    - Very large or long grids take the generator long, in C as here: 40 × 40 and 62 × 2
      weren't done after 12 seconds in C, while 30 × 30 took a fifth of a second. The
      presets take a few milliseconds each.
    - Between tries with other numbers under the same black squares, C doesn't reset how
      often it has used each number. This decides which numbers come out, so the port
      doesn't either.

  - Solo (`solo`): matches C for presets, parameter strings, the Custom dialog and the
    preference through both mid-ends, descriptions (every preset; some larger sizes and
    hard puzzles; random parameters), mutated descriptions, the solver on generated
    puzzles, some with a number changed, and on arbitrary blocks, cages and numbers,
    random play scripts (clicks, all keys, parts of the solution, raw moves and junk),
    winning, its corpus, palette parity and upstream's `solo.sav` through `fuzzpuzz`.
    Scripts, not in the repo, compared more: descriptions for about 190 kinds of puzzle
    with 20 to 100 seeds each, and the solver's log with `solosolver -v` on some 15,000
    puzzles. All were equal, apart from about 30 logs where C aborts or took too long.
    Canvas snapshots in Classic, Light and Dark at 48 and 96 pixels a tile: an X and a
    Killer puzzle with wrong numbers and sums, pencil marks and both kinds of selected
    square. The flash, jigsaws and 16 × 16 only at 48.
    Palette: C's nine colours, plus two (decided 2026-12-31). C draws all lines but
    those of cages in one colour. Here the lines around blocks have `border`, which
    stands out more than `grid` between the squares. The sums of cages have `sum`, a
    stronger amber than the cages' lines, as they are small. A lint test checks the
    contrast in Light and Dark.
    Graphics (decided 2026-12-31): from 64 pixels a tile, lines between squares and
    around cages get wider, which in C stay one pixel wide; numbers are in the middle of
    the square, or a little lower in Killer puzzles, where C's touch the sums; sums are
    at the same distance from the cage's lines everywhere; and pencil marks don't reach
    into sums and lines.
    Played in the desktop app on macOS (real window, computer use): a Killer puzzle to
    the end by mouse and keyboard, with a wrong sum, pencil marks and the flash; a
    jigsaw X puzzle with a wrong number, undo and Solve; the Type menu and the
    preference. The Custom dialog was only opened. Windows is still to do.

    Notes, found on the way:
    - C means to join the cages of Killer puzzles into larger ones, but never counts the
      pairs it could join, so it joins none. This decides which puzzles come out, so the
      port doesn't join any either.
    - When the solver has to guess in a Killer puzzle, it can take a dead end for a
      solution, in C as here. The generator uses this solver, so it may misjudge an
      Unreasonable Killer puzzle. When the solver ends in a dead end, Solve says that it
      can't find the solution, where C aborts.
    - C makes easier Killer puzzles from the Custom dialog if a preset without cages was
      chosen before, though the game ID is the same. The port always makes those that
      the game ID gives.
    - For some parameters the generator finds no puzzle and never ends, such as `2jk`, a
      jigsaw Killer puzzle of 2 × 2 squares. C wasn't done with that one after 15
      seconds either. The app can cancel it.

- **Phase 5: in progress** (the grid family):
  - `grid` (`Grid`, `Tiling`): all 19 tilings match C in every face, edge and dot, what
    connects them and the order of it all, for the ones that repeat at every size up to
    12 × 12, for the others with random descriptions and changed ones, and for Penrose
    descriptions of old versions (`G…`). Also equal are the descriptions with the generator
    state, size limits, messages, incentres and nearest edges. Upstream's unit tests in
    `hat-test --test` and `spectre-test` are ported. A script made the hat and spectre
    tables, and a check that isn't in the repo found all 7,000 entries equal to those
    of the compiled C headers;
  - `loopgen` (`generate_loop`): matches C for the loops, the generator state and every
    call of a bias function, on all tilings.

  Notes, found on the way:
  - Small Penrose, hat and spectre grids can come out empty: only whole tiles count, and
    of those only the ones around a dot that has tiles on all sides. C aborts on most of
    these grids, and `Grid::new` returns the empty grid. Of Penrose grids with 3 × 3, which
    Loopy allows, kites and darts are always empty and rhombs in 3 of 4 cases. Hats and
    spectres start at 6 × 6 there, where 3,000 random descriptions of each gave no empty
    grid.
  - C reads memory that it never set, or aborts, on Penrose and spectre descriptions with
    less than two characters. They are errors here.
  - A Penrose or spectre description can be too short for its grid. C and the port then
    make up the rest from the same fixed seed. For hats, both take the first possibility.
  - C's `generate_loop` never returns, or aborts, if the grid has one face or separate
    parts. Apart from 1 × 1 grids, only Cairo grids with one row or column have those. The
    port makes a loop in one part.

  - Pearl (`pearl`): matches C for presets, parameter strings, the Custom dialog and the
    preference through both mid-ends, descriptions with their solutions (every preset; some
    larger sizes; random parameters), mutated descriptions, the solver and hints on
    generated puzzles, some with a circle changed, and on arbitrary circles, random play
    scripts in both styles (clicks, drags, all keys, parts of the solution, raw moves and
    junk), winning by clicks, by one drag and by keys, its corpus, palette parity and
    upstream's `pearl.sav` through `fuzzpuzz`. A script, not in the repo, compared the
    solver's log with `pearlsolver -v` on some 11,000 puzzles, and all were equal. Canvas
    snapshots in Classic, Light and Dark of both styles at 31 and 62 pixels a tile, with
    lines, mistakes, crosses, a drag and the cursor; the flash only at 31.
    Palette: C draws lines, black circles, the outlines of circles and crosses in one
    black, which would swap black and white circles in Dark. Each has its own colour here,
    also the two outlines (decided 2026-12-31): `corner`, `corner_outline`,
    `straight_outline` and `cross`. C's highlight colour is left out, as nothing uses it. In
    Light and Dark the win flashes green, as white hardly shows there. Classic keeps C's
    colours. A lint test checks the contrast in Light and Dark.
    Graphics (decided 2026-12-31): from 49 pixels a tile, the grid's lines, crosses and
    the outlines of circles get wider than C's one pixel.
    Played in the desktop app on macOS (real window, computer use): a puzzle to the end
    with mouse and keyboard, crosses, a loop that is too short, undo, a hint, Solve, the
    Type menu and both styles, in Light, Dark and a user's theme. The Custom dialog was
    only opened. Windows is still to do.

    Notes, found on the way:
    - The preference "Puzzle appearance" changes the size of the picture, which no other
      preference does so far. So the app now lays the puzzle out again after Settings.
    - C means to take away black circles that a puzzle doesn't need, but tries the white
      ones a second time instead. This decides which puzzles come out, so the port does the
      same: a puzzle has all the black circles that its loop allows.
    - Large puzzles take the generator long: most loops have several solutions even with
      all circles, and it starts again. One Easy 14 × 12 puzzle took 23 seconds, and
      another wasn't done after 50. The presets take well under a second on average.
      The loop generator is as fast as C's.
    - Solve takes away all lines if the solver can't finish the puzzle, in C as here. That
      is possible for a game ID with a description, as the solution isn't known then.
    - A drag around a loop through all squares writes past the end of C's list. Here it
      works.
    - A save file can have lines or marks with only one half. C can then make a move that
      it refuses itself, and aborts. Here that move does nothing.

  - Loopy (`loopy`): matches C for presets with their submenu, parameter strings, the Custom
    dialog and the preferences through both mid-ends, descriptions (every preset; every kind
    of grid at every difficulty; random parameters), mutated descriptions, Solve on
    generated puzzles, some with a clue changed, and on arbitrary clues, random play scripts
    with all preferences (clicks with mouse and stylus, keys, parts of the solution, raw
    moves and junk), winning on every kind of grid, its corpus, palette parity and
    upstream's `loopy.sav` through `fuzzpuzz`. A script, not in the repo, compared the
    difficulty and the solution with `loopysolver` on 6,000 puzzles, and all were equal.
    Draw traces are equal at every tile size. Canvas snapshots in Classic, Light and Dark of
    squares at 32 and 64 pixels a tile, with lines, mistakes and marked edges; the flash and
    hidden edges only at 32; the other 17 grids solved, in Light and Dark.
    Palette: C draws lines, clues, dots and clues that are done in one black. Each has its
    own colour here (decided 2026-12-31): `line`, `clue`, `dot` and `clue_done`. In Light
    and Dark, done clues are green, edges without a line are clearer than C's, and the win
    flashes green. Classic keeps C's colours. A lint test checks the contrast in Light and
    Dark.
    Graphics: everything gets larger with the tiles already in C, so nothing changed.
    Played in the desktop app on macOS (real window, computer use): a puzzle of squares to
    the end with the mouse, marks, mistakes, undo, a hat puzzle with auto-follow, Solve, the
    submenu, the settings, and the Custom dialog with a size that is refused, in Light and a
    user's theme. Windows is still to do.

    Notes, found on the way:
    - Penrose grids can come out without any tile, and C aborts then. The generator tries
      another one here. Kites and darts with 3 columns had no tile in 20,000 tries at each
      height below 16, so these sizes are refused for new puzzles.
    - On Penrose grids with very few tiles there may be no Normal or Hard puzzle. The
      generator then never ends, in C as here. The app can cancel it.
    - On some puzzles without a solution, C aborts in Solve. The port draws the lines that it
      found until then.
    - If auto-follow goes all around a loop, the move lists its edges twice. C means to
      avoid that, but doesn't. The port does the same, as moves are in save files.

Differential tests (Rust vs C) live in `crates/c-oracle/tests/*_parity.rs`,
as modules of one test program, `tests/parity.rs`;
each ported module also keeps Rust-only unit tests, so `--no-oracle` runs
still check it.

**Deferred by design (decided when first needed, under the D5 policy):**
`criterion` vs `divan`; `fluent` vs
`rust-i18n`; the Markdown viewer crate. Swapping one for an equivalent
crate is a normal review item, not a new decision.

