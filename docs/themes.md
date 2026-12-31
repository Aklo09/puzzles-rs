# Writing a theme

A theme is a small TOML file that gives colours to the puzzles and to
the app around them. The app has three built in, Classic (the original
C colours), Light and Dark. You can add your own, usually by taking one
of these and changing a few colours.

## Where theme files go

Put the file in the `themes` folder of the app's own folder:

| OS | Folder |
|---|---|
| macOS | `~/Library/Application Support/puzzles-rs/themes/` |
| Linux | `~/.config/puzzles-rs/themes/` (or `$XDG_CONFIG_HOME/puzzles-rs/themes/`) |
| Windows | `%APPDATA%\puzzles-rs\themes\` |

Any file ending in `.toml` there is read; the file's name doesn't
matter, its `name` key does. Choose the theme in **Settings**, which
also shows that folder. The app watches it, so changes show as soon as
you save the file. Problems are listed in Settings, under the theme
choice: a file that can't be read, and keys that colour nothing,
such as a misspelt game or colour name (the theme is used without them).

## A first theme

```toml
name = "Aklo"          # as shown in Settings
extends = "Dark"       # take every colour you don't set from Dark
dark = true            # offered as a dark theme under "Follow system"

[roles]
done = "#d9de4a"       # satisfied clues, in every game that has them

[game.mosaic]
text_on_unmarked = "#e4e4e7"  # Mosaic's clues on undecided squares

[game.mosaic.overrides]
solved_on_blank = "#5b6000"   # satisfied clues on white squares only
```

* `name` must not be a built-in theme's (names compare without case).
* `extends` names the theme to take missing colours from. Without it,
  the theme must set every colour itself, so start from one.
* `dark` puts the theme among the dark ones; leave it out for a light
  theme.

Colours are any CSS colour (`"#d9de4a"`, `"gold"`, `"rgb(217 222 74)"`;
not transparent) or three numbers from 0 to 1 (`[0.85, 0.87, 0.29]`).

## How the sections work

- **`[roles]`** sets shared colours: `background`, `highlight`,
  `lowlight` (the two sides of 3D bevels), `ink`, `grid`, `cursor`,
  `error`, `flash`, `clue`, `user_entry`, `pencil`, `done`, `hint`,
  `selected`, `faint` and `filled` (shaded, "black" squares). They apply
  to every game whose palette uses that role.
- **`[series]`** sets colour lists: `pieces` (Guess's pegs, Flood's
  and Same Game's squares, and Map's regions), `numbers`, `binary`
  (Unruly's white and black squares) and `chains` (Signpost's squares: the
  first colour is for squares with a number, the other 15 for chains without
  one).
- **`[game.<game>]`** sets a game's own colours: the ones marked "its
  own" in the tables below. For Mosaic these are `unmarked`, `blank`,
  `text_on_unmarked`, `text_on_blank` and `text_on_marked`. Themes that
  extend yours inherit them.
- **`[game.<game>.overrides]`** replaces any of a game's colours, by its
  name in the tables below. Mosaic's are `background`, `unmarked`,
  `grid`, `marked`, `blank`, `solved_on_blank`, `error`, `cursor`,
  `text_on_unmarked`, `text_on_blank`, `text_on_marked` and
  `solved_on_marked`. Overrides apply only in this theme;
  themes that extend it don't inherit them.
- **`[ui]`** sets the app's own colours: `panel` (panels, toolbar and
  dialogs; by default the `background` role), `text` (by default `ink`)
  and `accent` (selections, highlighted controls and links; by default
  `selected`).

Game names are the game's name in lower case without spaces
(`mosaic`, `unruly`).

An override names a game's **colour**, not the role it comes from: in
Mosaic, `[game.mosaic.overrides] done = ...` colours nothing, because
Mosaic's colours that use the `done` role are called `solved_on_blank`
and `solved_on_marked`.

## Dark themes built on light ones

When a dark theme takes a colour from a light theme it extends (a role,
or a game's own colour), it doesn't use it as it is: it mirrors its
lightness around the background, keeping its hue, so a light grey on a
light background becomes a dark grey on a dark one. Colours computed
from others (the "×", "mixed" and "bevel" rows below) are computed as in
the light theme and mirrored too, except mixes with a series colour,
which use the dark theme's own colours. Series and anything the dark
theme sets itself are used as written. Dark, for example, extends Light and
sets every role and series itself.

## Each game's colours

"Its own" colours go under `[game.<game>]`; any colour can be replaced
under `[game.<game>.overrides]`. "× 0.5" is the other colour at half
its brightness; the bevel colours are the light and dark edges C draws
from a colour. A role or series colour changed in `[roles]` or
`[series]` changes every row that comes from it.


### Black Box

| Colour | Default |
|---|---|
| `background` | role `background` |
| `cover` | `background` × 0.5 |
| `lock` | `background` × 0.7 |
| `text` | role `ink` |
| `text_fired` | its own, under `[game.blackbox]` |
| `highlight` | role `highlight` |
| `lowlight` | role `lowlight` |
| `grid` | `background` × 0.9 |
| `ball` | its own, under `[game.blackbox]` |
| `wrong` | role `error` |
| `button` | its own, under `[game.blackbox]` |
| `cursor` | role `cursor` |
| `cursor_square` | its own, under `[game.blackbox]` |
| `cursor_ball` | its own, under `[game.blackbox]` |
| `cross` | its own, under `[game.blackbox]` |

### Bridges

| Colour | Default |
|---|---|
| `background` | role `background` |
| `foreground` | role `ink` |
| `flash` | its own, under `[game.bridges]` |
| `lowlight` | role `lowlight` |
| `selected` | its own, under `[game.bridges]` |
| `mark` | its own, under `[game.bridges]` |
| `hint` | its own, under `[game.bridges]` |
| `grid` | role `grid` |
| `error` | role `error` |
| `cursor` | its own, under `[game.bridges]` |
| `cross` | its own, under `[game.bridges]` |
| `number` | role `ink` |
| `locked_number` | its own, under `[game.bridges]` |
| `cursor_number` | its own, under `[game.bridges]` |

`mark` fills locked islands and is behind their bridges, and `cursor` fills the
island under the cursor. Numbers on them are in `locked_number` and
`cursor_number`, and on other islands in `number`. An island that is wrong has
its number in `error`, on any of the three. `lowlight` and `grid` are never
drawn.

### Cube

| Colour | Default |
|---|---|
| `background` | role `background` |
| `border` | role `grid` |
| `blue` | its own, under `[game.cube]` |
| `face` | its own, under `[game.cube]` |
| `blue_face` | its own, under `[game.cube]` |
| `edge` | role `ink` |

`border` is for the lines of the grid; `face`, `blue_face` and `edge` are
the rolling solid.

### Dominosa

| Colour | Default |
|---|---|
| `background` | role `background` |
| `text` | role `ink` |
| `domino` | its own, under `[game.dominosa]` |
| `clash` | its own, under `[game.dominosa]` |
| `domino_text` | its own, under `[game.dominosa]` |
| `line` | `background` × 0.6666667 |
| `highlight1` | its own, under `[game.dominosa]` |
| `highlight2` | its own, under `[game.dominosa]` |
| `domino_highlight1` | its own, under `[game.dominosa]` |
| `domino_highlight2` | its own, under `[game.dominosa]` |
| `cursor` | its own, under `[game.dominosa]` |
| `domino_cursor` | its own, under `[game.dominosa]` |

`clash` fills dominoes that are there twice. Numbers without a domino are in
`text`, or in `highlight1` and `highlight2` when highlighted, and the cursor
there is in `cursor`. On dominoes, repeated ones too, these are `domino_text`,
`domino_highlight1`, `domino_highlight2` and `domino_cursor`. The flash swaps
`domino` and `domino_text`.

### Fifteen

| Colour | Default |
|---|---|
| `background` | role `background` |
| `text` | role `ink` |
| `highlight` | role `highlight` |
| `lowlight` | role `lowlight` |

### Filling

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `selected` | its own, under `[game.filling]` |
| `complete` | its own, under `[game.filling]` |
| `wrong` | its own, under `[game.filling]` |
| `user` | role `user_entry` |
| `cursor` | its own, under `[game.filling]` |
| `clue` | role `clue` |
| `border` | role `ink` |

`grid` is for the thin lines between squares, `border` for the thick ones
around the grid and between regions. `selected`, `complete` and `wrong`
fill squares: selected ones, regions of the right size, and regions that
are too large or can't grow. `cursor` is the outline in the square under
the cursor.

### Flip

| Colour | Default |
|---|---|
| `background` | role `background` |
| `wrong` | `background` × 0.33333334 |
| `right` | its own, under `[game.flip]` |
| `grid` | role `grid` |
| `diag` | `grid` × 1 |
| `hint` | role `hint` |
| `cursor` | role `cursor` |

### Flood

| Colour | Default |
|---|---|
| `background` | role `background` |
| `separator` | role `grid` |
| `colour1` | series `pieces`, colour 1 |
| `colour2` | series `pieces`, colour 2 |
| `colour3` | series `pieces`, colour 3 |
| `colour4` | series `pieces`, colour 4 |
| `colour5` | series `pieces`, colour 5 |
| `colour6` | series `pieces`, colour 6 |
| `colour7` | series `pieces`, colour 7 |
| `colour8` | series `pieces`, colour 8 |
| `colour9` | series `pieces`, colour 9 |
| `colour10` | series `pieces`, colour 10 |
| `highlight` | role `highlight` |
| `lowlight` | role `lowlight` |
| `cursor` | its own, under `[game.flood]` |
| `next_move` | its own, under `[game.flood]` |

### Galaxies

| Colour | Default |
|---|---|
| `background` | role `background` |
| `white_region` | its own, under `[game.galaxies]` |
| `black_region` | its own, under `[game.galaxies]` |
| `white_dot` | its own, under `[game.galaxies]` |
| `black_dot` | its own, under `[game.galaxies]` |
| `grid` | its own, under `[game.galaxies]` |
| `line` | role `ink` |
| `arrow` | its own, under `[game.galaxies]` |
| `cursor` | role `cursor` |
| `dot_outline` | its own, under `[game.galaxies]` |
| `black_region_grid` | its own, under `[game.galaxies]` |
| `black_region_cursor` | its own, under `[game.galaxies]` |
| `white_dot_cursor` | its own, under `[game.galaxies]` |
| `black_dot_cursor` | its own, under `[game.galaxies]` |

`white_region` and `black_region` fill finished regions by the colour of their
dot. Black dots are only in puzzles that make a picture. `line` is for the
player's lines and the frame, which are drawn on both and on the background, and
so are arrows while they are being dragged. `grid` is for the thin lines between
squares, and `black_region_grid` for those in black regions. The keyboard cursor
is `cursor`, or `black_region_cursor` in or beside a black region. It fills a dot
with `white_dot_cursor` or `black_dot_cursor`.

### Guess

| Colour | Default |
|---|---|
| `background` | role `background` |
| `frame` | role `ink` |
| `cursor` | role `cursor` |
| `markable` | its own, under `[game.guess]` |
| `hold` | its own, under `[game.guess]` |
| `empty` | `background` × 0.6666667 |
| `peg1` | series `pieces`, colour 1 |
| `peg2` | series `pieces`, colour 2 |
| `peg3` | series `pieces`, colour 3 |
| `peg4` | series `pieces`, colour 4 |
| `peg5` | series `pieces`, colour 5 |
| `peg6` | series `pieces`, colour 6 |
| `peg7` | series `pieces`, colour 7 |
| `peg8` | series `pieces`, colour 8 |
| `peg9` | series `pieces`, colour 9 |
| `peg10` | series `pieces`, colour 10 |
| `correct_place` | its own, under `[game.guess]` |
| `correct_colour` | its own, under `[game.guess]` |


### Inertia

| Colour | Default |
|---|---|
| `background` | role `background` |
| `outline` | its own, under `[game.inertia]` |
| `wall_light` | its own, under `[game.inertia]` |
| `wall_dark` | its own, under `[game.inertia]` |
| `player` | its own, under `[game.inertia]` |
| `dead_player` | its own, under `[game.inertia]` |
| `mine` | its own, under `[game.inertia]` |
| `gem` | its own, under `[game.inertia]` |
| `wall` | its own, under `[game.inertia]` |
| `hint` | its own, under `[game.inertia]` |
| `grid` | its own, under `[game.inertia]` |
| `stop` | role `ink` |
| `glint` | its own, under `[game.inertia]` |
| `won_flash` | role `flash` |
| `dead_flash` | its own, under `[game.inertia]` |

`outline` is for the ball, the gems and the arrow that shows a solution;
`stop` is for the circles that hold the ball.

### Keen

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `user` | role `user_entry` |
| `highlight` | its own, under `[game.keen]` |
| `error` | role `error` |
| `pencil` | role `pencil` |
| `clue` | role `clue` |
| `border` | role `ink` |

Squares are in `background`, with lines in `border` around blocks and in `grid`
between the squares of a block. The selected square is filled with `highlight`, or
only its corner for pencil marks, and when the puzzle is solved, all squares flash in
it. Numbers that are twice in a row or column are in `error`, and so is the clue of a
filled block that doesn't fit it.

### Light Up

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `black` | role `filled` |
| `light` | its own, under `[game.lightup]` |
| `lit` | its own, under `[game.lightup]` |
| `error` | its own, under `[game.lightup]` |
| `cursor` | role `cursor` |
| `lit_cursor` | its own, under `[game.lightup]` |
| `black_cursor` | its own, under `[game.lightup]` |
| `clue` | its own, under `[game.lightup]` |
| `error_clue` | its own, under `[game.lightup]` |
| `light_outline` | its own, under `[game.lightup]` |
| `mark` | role `ink` |
| `lit_mark` | its own, under `[game.lightup]` |
| `flash` | its own, under `[game.lightup]` |

Lights are in `light` with a line around them in `light_outline`, or in `error`
where another light reaches them. Squares are in `lit` when a light reaches them.
Numbers are on `black` squares, in `clue` or, when wrong, in `error_clue`. The spot
on a square that can't have a light is `mark`, or `lit_mark` if the square is lit,
and the keyboard cursor is `cursor`, `lit_cursor` or `black_cursor`, depending on
the square.

### Loopy

| Colour | Default |
|---|---|
| `background` | role `background` |
| `line` | role `ink` |
| `unknown_line` | its own, under `[game.loopy]` |
| `flash` | its own, under `[game.loopy]` |
| `error` | role `error` |
| `clue_done` | role `done` |
| `no_line` | its own, under `[game.loopy]` |
| `clue` | role `clue` |
| `dot` | role `ink` |

Edges are in `line` if they are in the loop, thinner and in `no_line` if you marked that they
aren't, and in `unknown_line` before that. A preference hides those in `no_line`. Numbers are
in `clue`, or in `clue_done` when all edges around them are decided and right. Wrong edges
and numbers are in `error`. When the puzzle is solved, the loop flashes in `flash`.

### Magnets

| Colour | Default |
|---|---|
| `background` | role `background` |
| `flash` | its own, under `[game.magnets]` |
| `empty` | its own, under `[game.magnets]` |
| `clue` | role `clue` |
| `error_clue` | role `error` |
| `cursor` | its own, under `[game.magnets]` |
| `done_clue` | its own, under `[game.magnets]` |
| `neutral` | its own, under `[game.magnets]` |
| `negative` | its own, under `[game.magnets]` |
| `positive` | its own, under `[game.magnets]` |
| `mark` | its own, under `[game.magnets]` |
| `symbol` | its own, under `[game.magnets]` |
| `error_symbol` | its own, under `[game.magnets]` |
| `cursor_symbol` | its own, under `[game.magnets]` |
| `cursor_error_symbol` | its own, under `[game.magnets]` |
| `cursor_mark` | its own, under `[game.magnets]` |

Dominoes are `empty`, `neutral`, or `positive` and `negative` for the two ends
of a magnet. The signs and crosses on them are in `symbol`, the signs of equal
ends that touch in `error_symbol`, and question marks, which are only on empty
dominoes, in `mark`. The keyboard cursor fills its half of a domino with
`cursor`, whatever is there, so what is drawn on it has colours of its own:
`cursor_symbol`, `cursor_error_symbol` and `cursor_mark`. Numbers are in `clue`,
`error_clue` when wrong, or `done_clue` when ticked off. `flash` is the border
around the dominoes when the puzzle is solved.

### Map

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | its own, under `[game.map]` |
| `colour0` | series `pieces`, colour 1 |
| `colour1` | series `pieces`, colour 2 |
| `colour2` | series `pieces`, colour 3 |
| `colour3` | series `pieces`, colour 4 |
| `error` | its own, under `[game.map]` |
| `error_text` | its own, under `[game.map]` |
| `number` | role `ink` |
| `coloured_number` | its own, under `[game.map]` |
| `cursor` | role `cursor` |
| `coloured_cursor` | its own, under `[game.map]` |
| `coloured_grid` | its own, under `[game.map]` |

The colours that start with `coloured_` are for drawing on or next to coloured
regions, and the others for regions without a colour. `error` can be on a
region of any colour, also on a red one.

### Mosaic

| Colour | Default |
|---|---|
| `background` | role `background` |
| `unmarked` | its own, under `[game.mosaic]` |
| `grid` | role `grid` |
| `marked` | role `filled` |
| `blank` | its own, under `[game.mosaic]` |
| `solved_on_blank` | role `done` |
| `error` | role `error` |
| `cursor` | role `cursor` |
| `text_on_unmarked` | its own, under `[game.mosaic]` |
| `text_on_blank` | its own, under `[game.mosaic]` |
| `text_on_marked` | its own, under `[game.mosaic]` |
| `solved_on_marked` | role `done` |

### Net

| Colour | Default |
|---|---|
| `background` | role `background` |
| `locked` | `background` × 0.75 |
| `border` | `background` × 0.5 |
| `wire` | role `ink` |
| `endpoint` | its own, under `[game.net]` |
| `powered` | its own, under `[game.net]` |
| `barrier` | its own, under `[game.net]` |
| `error` | role `error` |
| `powered_outline` | its own, under `[game.net]` |
| `error_outline` | its own, under `[game.net]` |
| `barrier_outline` | its own, under `[game.net]` |
| `box_outline` | its own, under `[game.net]` |
| `source` | role `ink` |
| `cursor` | role `cursor` |
| `cursor_locked` | its own, under `[game.net]` |

### Netslide

| Colour | Default |
|---|---|
| `background` | role `background` |
| `flashing` | `background` × 0.75 |
| `border` | `background` × 0.5 |
| `wire` | role `ink` |
| `endpoint` | its own, under `[game.netslide]` |
| `powered` | its own, under `[game.netslide]` |
| `barrier` | its own, under `[game.netslide]` |
| `arrow` | `background` × 0.8 |
| `arrow_outline` | role `ink` |
| `cursor_arrow` | role `cursor` |
| `powered_outline` | its own, under `[game.netslide]` |
| `barrier_outline` | its own, under `[game.netslide]` |
| `box_outline` | its own, under `[game.netslide]` |
| `centre` | role `ink` |

### Palisade

| Colour | Default |
|---|---|
| `background` | role `background` |
| `flash` | role `lowlight` |
| `wall` | role `ink` |
| `undecided` | its own, under `[game.palisade]` |
| `no_wall` | `background` × 0.9 |
| `error` | role `error` |
| `clue` | role `clue` |
| `cursor` | role `cursor` |

### Pattern

| Colour | Default |
|---|---|
| `background` | role `background` |
| `empty` | its own, under `[game.pattern]` |
| `full` | its own, under `[game.pattern]` |
| `text` | role `clue` |
| `unknown` | its own, under `[game.pattern]` |
| `grid` | its own, under `[game.pattern]` |
| `cursor` | its own, under `[game.pattern]` |
| `error` | role `error` |
| `cursor_guide` | its own, under `[game.pattern]` |
| `empty_cursor` | its own, under `[game.pattern]` |
| `full_cursor` | its own, under `[game.pattern]` |

White squares are `empty`, black ones `full`, and those without a colour yet
`unknown`; each has its own colour for the keyboard cursor, in the order
`empty_cursor`, `full_cursor` and `cursor`. Numbers are in `text`, in `error` when
the runs in their line don't match, and in `cursor_guide` in the cursor's column
and row.

### Pearl

| Colour | Default |
|---|---|
| `background` | role `background` |
| `cursor_square` | its own, under `[game.pearl]` |
| `line` | role `ink` |
| `straight` | its own, under `[game.pearl]` |
| `error` | role `error` |
| `grid` | role `grid` |
| `flash` | its own, under `[game.pearl]` |
| `drag_on` | its own, under `[game.pearl]` |
| `drag_off` | its own, under `[game.pearl]` |
| `corner` | its own, under `[game.pearl]` |
| `corner_outline` | its own, under `[game.pearl]` |
| `straight_outline` | its own, under `[game.pearl]` |
| `cross` | role `ink` |

White circles, where the loop goes straight on, are in `straight`, and black ones, where it
turns, in `corner`, each with its own outline. While you drag, new lines are in `drag_on`,
and lines that go away in `drag_off`. A `cross` marks that there is no line. Wrong lines are
in `error`, and so is a ring around a wrong circle. The keyboard cursor fills its square in
`cursor_square`. When the puzzle is solved, the lines and circles flash in `flash`.

### Pegs

| Colour | Default |
|---|---|
| `background` | role `background` |
| `highlight` | role `highlight` |
| `lowlight` | role `lowlight` |
| `peg` | its own, under `[game.pegs]` |
| `cursor_peg` | its own, under `[game.pegs]` |
| `hole` | role `lowlight` |
| `cursor_hole` | its own, under `[game.pegs]` |

### Range

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `error` | role `error` |
| `cursor` | its own, under `[game.range]` |
| `black` | role `filled` |
| `ink` | role `ink` |
| `dot` | role `ink` |
| `flash` | its own, under `[game.range]` |
| `cursor_black` | its own, under `[game.range]` |
| `cursor_error` | its own, under `[game.range]` |

`cursor` fills the square under the cursor, `cursor_black` does if that
square is black, and `cursor_error` if it is black and breaks a rule.

### Rectangles

| Colour | Default |
|---|---|
| `background` | role `background` |
| `correct` | its own, under `[game.rectangles]` |
| `line` | role `ink` |
| `clue` | role `clue` |
| `grid` | its own, under `[game.rectangles]` |
| `drag` | its own, under `[game.rectangles]` |
| `erase` | its own, under `[game.rectangles]` |
| `cursor` | its own, under `[game.rectangles]` |
| `correct_cursor` | its own, under `[game.rectangles]` |

`correct` fills finished rectangles, with one number that is their area.
`line` is for the player's lines and the frame, `grid` for the thin lines
between squares. The outline of a rectangle is in `drag` while it is being
drawn, and in `erase` while the lines inside it are being cleared. The square
under the keyboard cursor is filled with `correct_cursor` if it is in a finished
rectangle, and with `cursor` if not. Numbers are drawn on all four fills.

### Same Game

| Colour | Default |
|---|---|
| `background` | role `background` |
| `colour1` | series `pieces`, colour 4 |
| `colour2` | series `pieces`, colour 3 |
| `colour3` | series `pieces`, colour 1 |
| `colour4` | series `pieces`, colour 2 |
| `colour5` | series `pieces`, colour 6 |
| `colour6` | series `pieces`, colour 8 |
| `colour7` | series `pieces`, colour 5 |
| `colour8` | series `pieces`, colour 9 |
| `colour9` | series `pieces`, colour 10 |
| `stuck` | its own, under `[game.samegame]` |
| `selected` | its own, under `[game.samegame]` |
| `highlight` | role `highlight` |
| `lowlight` | role `lowlight` |
| `cursor` | its own, under `[game.samegame]` |
| `cursor_empty` | its own, under `[game.samegame]` |
| `cursor_selected` | its own, under `[game.samegame]` |

### Signpost

| Colour | Default |
|---|---|
| `background` | role `background` |
| `highlight` | role `highlight` |
| `lowlight` | role `lowlight` |
| `grid` | role `grid` |
| `cursor` | role `cursor` |
| `error` | role `error` |
| `drag_origin` | its own, under `[game.signpost]` |
| `arrow` | role `ink` |
| `dim_arrow` | `background` mixed with `arrow` (0.1) |
| `number` | role `ink` |
| `given` | its own, under `[game.signpost]` |
| `linked_given` | `square0` mixed with `given` (0.3) |
| `square0` | series `chains`, colour 1 |
| `square1` | series `chains`, colour 2 |
| `square2` | series `chains`, colour 3 |
| `square3` | series `chains`, colour 4 |
| `square4` | series `chains`, colour 5 |
| `square5` | series `chains`, colour 6 |
| `square6` | series `chains`, colour 7 |
| `square7` | series `chains`, colour 8 |
| `square8` | series `chains`, colour 9 |
| `square9` | series `chains`, colour 10 |
| `square10` | series `chains`, colour 11 |
| `square11` | series `chains`, colour 12 |
| `square12` | series `chains`, colour 13 |
| `square13` | series `chains`, colour 14 |
| `square14` | series `chains`, colour 15 |
| `square15` | series `chains`, colour 16 |
| `linked0` | `square0` mixed with `number` (0.3) |
| `linked1` | `square1` mixed with `number` (0.3) |
| `linked2` | `square2` mixed with `number` (0.3) |
| `linked3` | `square3` mixed with `number` (0.3) |
| `linked4` | `square4` mixed with `number` (0.3) |
| `linked5` | `square5` mixed with `number` (0.3) |
| `linked6` | `square6` mixed with `number` (0.3) |
| `linked7` | `square7` mixed with `number` (0.3) |
| `linked8` | `square8` mixed with `number` (0.3) |
| `linked9` | `square9` mixed with `number` (0.3) |
| `linked10` | `square10` mixed with `number` (0.3) |
| `linked11` | `square11` mixed with `number` (0.3) |
| `linked12` | `square12` mixed with `number` (0.3) |
| `linked13` | `square13` mixed with `number` (0.3) |
| `linked14` | `square14` mixed with `number` (0.3) |
| `linked15` | `square15` mixed with `number` (0.3) |
| `dim0` | `square0` mixed with `number` (0.1) |
| `dim1` | `square1` mixed with `number` (0.1) |
| `dim2` | `square2` mixed with `number` (0.1) |
| `dim3` | `square3` mixed with `number` (0.1) |
| `dim4` | `square4` mixed with `number` (0.1) |
| `dim5` | `square5` mixed with `number` (0.1) |
| `dim6` | `square6` mixed with `number` (0.1) |
| `dim7` | `square7` mixed with `number` (0.1) |
| `dim8` | `square8` mixed with `number` (0.1) |
| `dim9` | `square9` mixed with `number` (0.1) |
| `dim10` | `square10` mixed with `number` (0.1) |
| `dim11` | `square11` mixed with `number` (0.1) |
| `dim12` | `square12` mixed with `number` (0.1) |
| `dim13` | `square13` mixed with `number` (0.1) |
| `dim14` | `square14` mixed with `number` (0.1) |
| `dim15` | `square15` mixed with `number` (0.1) |
| `dim_square0` | `background` mixed with `square0` (0.5) |
| `dim_square1` | `background` mixed with `square1` (0.5) |
| `dim_square2` | `background` mixed with `square2` (0.5) |
| `dim_square3` | `background` mixed with `square3` (0.5) |
| `dim_square4` | `background` mixed with `square4` (0.5) |
| `dim_square5` | `background` mixed with `square5` (0.5) |
| `dim_square6` | `background` mixed with `square6` (0.5) |
| `dim_square7` | `background` mixed with `square7` (0.5) |
| `dim_square8` | `background` mixed with `square8` (0.5) |
| `dim_square9` | `background` mixed with `square9` (0.5) |
| `dim_square10` | `background` mixed with `square10` (0.5) |
| `dim_square11` | `background` mixed with `square11` (0.5) |
| `dim_square12` | `background` mixed with `square12` (0.5) |
| `dim_square13` | `background` mixed with `square13` (0.5) |
| `dim_square14` | `background` mixed with `square14` (0.5) |
| `dim_square15` | `background` mixed with `square15` (0.5) |

`given` is for the puzzle's own numbers, and `drag_origin` for the arrow of
the square a drag starts from. The `linked` colours are for arrows and
numbers that need no more links, and the `dim` ones for squares that a drag
can't end on. `highlight` and `lowlight` aren't used.

### Singles

| Colour | Default |
|---|---|
| `background` | role `background` |
| `flash` | its own, under `[game.singles]` |
| `black` | role `filled` |
| `number` | role `clue` |
| `circle` | role `ink` |
| `black_number` | its own, under `[game.singles]` |
| `grid` | role `grid` |
| `cursor` | role `cursor` |
| `cursor_black` | its own, under `[game.singles]` |
| `error` | role `error` |

Squares that the player blackens are in `black`, or in `error` if they touch. Their
numbers, shown if the player wants them, are in `black_number`, and the cursor there is
in `cursor_black`. Both must show on `black` and on `error`. Numbers on other squares
that break a rule are in `error`, with their circles. When the puzzle is solved, white
squares flash in `flash`.

### Sixteen

| Colour | Default |
|---|---|
| `background` | role `background` |
| `text` | role `ink` |
| `highlight` | role `highlight` |
| `lowlight` | role `lowlight` |
| `arrow` | role `lowlight` |
| `arrow_outline` | role `ink` |
| `cursor_arrow` | role `cursor` |
| `cursor_tile` | role `cursor` |
| `text_on_cursor` | its own, under `[game.sixteen]` |

### Slant

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `ink` | role `ink` |
| `slant1` | role `ink` |
| `slant2` | role `ink` |
| `error` | role `error` |
| `cursor` | its own, under `[game.slant]` |
| `filled_square` | role `background` |
| `grounded` | `background` mixed with `ink` (0.3) |

### Solo

| Colour | Default |
|---|---|
| `background` | role `background` |
| `diagonals` | its own, under `[game.solo]` |
| `grid` | role `grid` |
| `clue` | role `clue` |
| `user` | role `user_entry` |
| `highlight` | its own, under `[game.solo]` |
| `error` | role `error` |
| `pencil` | role `pencil` |
| `cage` | its own, under `[game.solo]` |
| `border` | role `ink` |
| `sum` | its own, under `[game.solo]` |

Squares are in `background`, or in `diagonals` on the diagonals of an X puzzle, with
lines in `border` around blocks and in `grid` between the squares of a block. The
selected square is filled with `highlight`, or only its corner for pencil marks, and when
the puzzle is solved, all squares flash in it. The cages of a Killer puzzle have lines in
`cage` and their sum in `sum`. Numbers that break a rule are in `error`, and so are the
sum and lines of a filled cage that doesn't add up.

### Tents

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | its own, under `[game.tents]` |
| `grass` | its own, under `[game.tents]` |
| `trunk` | its own, under `[game.tents]` |
| `leaf` | its own, under `[game.tents]` |
| `tent` | its own, under `[game.tents]` |
| `error` | its own, under `[game.tents]` |
| `error_mark` | its own, under `[game.tents]` |
| `error_trunk` | its own, under `[game.tents]` |
| `clue` | role `clue` |
| `error_clue` | role `error` |
| `cursor` | its own, under `[game.tents]` |
| `grass_cursor` | its own, under `[game.tents]` |
| `error_outline` | its own, under `[game.tents]` |

Squares with a tree, a tent or grass are filled with `grass`; the rest show the
`background`. `error` is for trees and tents without a partner (a tree's trunk is
then in `error_trunk`), and for the warnings where two tents touch, which have an
exclamation mark in `error_mark` and a line around them in `error_outline`.
Numbers are in `clue`, or in `error_clue` when wrong. The keyboard cursor is
`grass_cursor` on `grass` and `cursor` elsewhere.

### Towers

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `user` | role `user_entry` |
| `highlight` | its own, under `[game.towers]` |
| `error` | role `error` |
| `pencil` | role `pencil` |
| `done` | its own, under `[game.towers]` |
| `clue` | role `clue` |
| `left_side` | its own, under `[game.towers]` |
| `front_side` | its own, under `[game.towers]` |

The tops of towers and empty squares are in `background`, the sides of towers in
`left_side` and `front_side`, and all edges in `grid`. The selected square is filled
with `highlight`, its tower's sides too, or only its corner for pencil marks. When
the puzzle is solved, all squares flash in `highlight`. The heights that the player
put in are in `user`. Those that are given and the numbers around the grid are in
`clue`, but numbers marked as done are in `done`.

### Train Tracks

| Colour | Default |
|---|---|
| `background` | role `background` |
| `track_background` | its own, under `[game.traintracks]` |
| `grid` | role `grid` |
| `clue` | role `clue` |
| `cursor` | role `cursor` |
| `track` | its own, under `[game.traintracks]` |
| `track_clue` | its own, under `[game.traintracks]` |
| `sleeper` | its own, under `[game.traintracks]` |
| `drag_on` | its own, under `[game.traintracks]` |
| `drag_off` | its own, under `[game.traintracks]` |
| `error` | role `error` |
| `flash` | its own, under `[game.traintracks]` |
| `error_background` | its own, under `[game.traintracks]` |
| `mark` | its own, under `[game.traintracks]` |
| `drag_on_mark` | its own, under `[game.traintracks]` |
| `drag_off_mark` | its own, under `[game.traintracks]` |

Squares with a track are `track_background`. Rails are `track`, or `track_clue`
where they are given, and `error` or `flash` instead when they are wrong or the
puzzle is solved; `sleeper` is between them. Wrong numbers are `error` on
`error_background`. Crosses are `mark`. What a drag would add is `drag_on`, or
`drag_on_mark` for crosses, and what it would clear `drag_off` or `drag_off_mark`.

### Twiddle

| Colour | Default |
|---|---|
| `background` | role `background` |
| `text` | role `ink` |
| `highlight` | role `highlight` |
| `highlight_gentle` | its own, under `[game.twiddle]` |
| `lowlight` | role `lowlight` |
| `lowlight_gentle` | its own, under `[game.twiddle]` |
| `cursor_highlight` | role `cursor` |
| `cursor_lowlight` | role `cursor` |
| `orientation` | its own, under `[game.twiddle]` |

### Undead

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `text` | role `clue` |
| `error` | role `error` |
| `highlight` | its own, under `[game.undead]` |
| `flash` | role `flash` |
| `ghost` | its own, under `[game.undead]` |
| `zombie` | its own, under `[game.undead]` |
| `vampire` | its own, under `[game.undead]` |
| `done` | its own, under `[game.undead]` |
| `outline` | its own, under `[game.undead]` |
| `eye` | its own, under `[game.undead]` |
| `hair` | its own, under `[game.undead]` |

Monsters are filled with `ghost`, `zombie` and `vampire`, and have an `outline`.
`eye` is also the colour of their teeth and tongues, and only vampires have `hair`.
Mirrors, numbers and letters are in `text`; numbers marked as done are in `done`,
as are those of monsters that are all in the maze. The selected square is filled
with `highlight`, or its corner for pencil marks. When the puzzle is solved,
outlines, hair and `text` flash in `flash`.

### Unequal

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `clue` | role `clue` |
| `user` | role `user_entry` |
| `error` | role `error` |
| `pencil` | role `pencil` |
| `highlight` | its own, under `[game.unequal]` |
| `done` | its own, under `[game.unequal]` |
| `bar` | its own, under `[game.unequal]` |

Squares are in `background` with an outline in `grid`. The selected one is filled with
`highlight`, or only its corner for pencil marks, and when the puzzle is solved, all
squares flash in it. Given numbers and the signs between squares are in `clue`, and the
bars of Adjacent mode in `bar`. Signs and bars marked as done are in `done`. Those that
the numbers next to them don't fit are in `error`, and so is the outline of a bar that
is missing.

### Untangle

| Colour | Default |
|---|---|
| `background` | role `background` |
| `edge` | its own, under `[game.untangle]` |
| `crossed_edge` | role `error` |
| `outline` | its own, under `[game.untangle]` |
| `point` | its own, under `[game.untangle]` |
| `dragged_point` | its own, under `[game.untangle]` |
| `cursor_point` | its own, under `[game.untangle]` |
| `neighbour_point` | its own, under `[game.untangle]` |
| `flash1` | its own, under `[game.untangle]` |
| `flash2` | its own, under `[game.untangle]` |
| `number` | its own, under `[game.untangle]` |
| `dragged_number` | its own, under `[game.untangle]` |
| `cursor_number` | its own, under `[game.untangle]` |
| `neighbour_number` | its own, under `[game.untangle]` |

Lines are drawn in `edge`, or in `crossed_edge` if they cross another and the
preference to show that is on. Points have an `outline`. The one being moved is
filled with `dragged_point`, those joined to it with `neighbour_point`, and the one
selected with the keyboard with `cursor_point`. Points shown as numbers have the
four `number` colours instead, straight on the background. When the puzzle is
solved, the background flashes between `flash1` and `flash2`.

### Unruly

| Colour | Default |
|---|---|
| `background` | role `background` |
| `grid` | role `grid` |
| `empty` | its own, under `[game.unruly]` |
| `zero` | series `binary`, colour 1 |
| `zero_highlight` | bevel highlight of `zero` |
| `zero_lowlight` | bevel lowlight of `zero` |
| `one` | series `binary`, colour 2 |
| `one_highlight` | bevel highlight of `one` |
| `one_lowlight` | bevel lowlight of `one` |
| `cursor` | role `cursor` |
| `error` | role `error` |


