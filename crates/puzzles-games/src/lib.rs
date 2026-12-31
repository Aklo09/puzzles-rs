//! The puzzles of the collection.
//!
//! Each puzzle is a module implementing the `Game` trait from
//! `puzzles-core`, behind a cargo feature of the same name (all enabled by
//! default). The crate also exports the registry of all available games.
//! See `docs/porting-plan.md` (decision D3).
//!
//! `nullgame`, C's template for new games, sits behind a feature of its
//! own that is off by default; it is never in the registry.

#[cfg(feature = "blackbox")]
pub mod blackbox;
#[cfg(feature = "bridges")]
pub mod bridges;
#[cfg(feature = "cube")]
pub mod cube;
#[cfg(feature = "dominosa")]
pub mod dominosa;
#[cfg(feature = "fifteen")]
pub mod fifteen;
#[cfg(feature = "filling")]
pub mod filling;
#[cfg(feature = "flip")]
pub mod flip;
#[cfg(feature = "flood")]
pub mod flood;
#[cfg(feature = "galaxies")]
pub mod galaxies;
#[cfg(feature = "guess")]
pub mod guess;
#[cfg(feature = "inertia")]
pub mod inertia;
#[cfg(feature = "keen")]
pub mod keen;
#[cfg(feature = "lightup")]
pub mod lightup;
#[cfg(feature = "loopy")]
pub mod loopy;
#[cfg(feature = "magnets")]
pub mod magnets;
#[cfg(feature = "map")]
pub mod map;
#[cfg(feature = "mosaic")]
pub mod mosaic;
#[cfg(feature = "net")]
pub mod net;
#[cfg(feature = "netslide")]
pub mod netslide;
#[cfg(any(feature = "net", feature = "netslide"))]
mod network;
#[cfg(feature = "nullgame")]
pub mod nullgame;
#[cfg(feature = "palisade")]
pub mod palisade;
#[cfg(feature = "pattern")]
pub mod pattern;
#[cfg(feature = "pearl")]
pub mod pearl;
#[cfg(feature = "pegs")]
pub mod pegs;
#[cfg(feature = "range")]
pub mod range;
#[cfg(feature = "rect")]
pub mod rect;
#[cfg(feature = "samegame")]
pub mod samegame;
#[cfg(feature = "signpost")]
pub mod signpost;
#[cfg(feature = "singles")]
pub mod singles;
#[cfg(feature = "sixteen")]
pub mod sixteen;
#[cfg(feature = "slant")]
pub mod slant;
#[cfg(feature = "solo")]
pub mod solo;
#[cfg(feature = "tents")]
pub mod tents;
#[cfg(feature = "towers")]
pub mod towers;
#[cfg(feature = "tracks")]
pub mod tracks;
#[cfg(feature = "twiddle")]
pub mod twiddle;
#[cfg(feature = "undead")]
pub mod undead;
#[cfg(feature = "unequal")]
pub mod unequal;
#[cfg(feature = "unruly")]
pub mod unruly;
#[cfg(feature = "untangle")]
pub mod untangle;

use puzzles_core::erased::Puzzle;
use puzzles_core::game::Game;
use puzzles_core::midend::{Midend, MidendOptions};
use puzzles_core::palette::PaletteEntry;

/// A game in the registry.
#[derive(Clone, Copy, Debug)]
pub struct GameInfo {
    /// The game's name (its `Game::NAME`), as in save files.
    pub name: &'static str,
    /// A few words saying what kind of puzzle it is (upstream's
    /// `DESCRIPTION` in `CMakeLists.txt`), such as "Sliding block puzzle".
    pub description: &'static str,
    /// What the player has to do, in one sentence (upstream's
    /// `OBJECTIVE`).
    pub objective: &'static str,
    /// The game's colours (its `Game::PALETTE`), for checking themes
    /// without a mid-end.
    pub palette: &'static [PaletteEntry],
    new: fn(&[u8], bool, MidendOptions) -> Box<dyn Puzzle>,
}

impl GameInfo {
    const fn of<G: Game>(description: &'static str, objective: &'static str) -> Self {
        Self {
            name: G::NAME,
            description,
            objective,
            palette: G::PALETTE,
            new: |seed, interactive, options| {
                Box::new(Midend::<G>::new(seed, interactive, options))
            },
        }
    }

    /// A mid-end for this game; see [`Midend::new`].
    #[must_use]
    pub fn new_midend(
        &self,
        seed: &[u8],
        interactive: bool,
        options: MidendOptions,
    ) -> Box<dyn Puzzle> {
        (self.new)(seed, interactive, options)
    }
}

/// Every game built in, in C's order (alphabetical).
pub const GAMES: &[GameInfo] = &[
    #[cfg(feature = "blackbox")]
    GameInfo::of::<blackbox::BlackBox>(
        "Ball-finding puzzle",
        "Find the hidden balls in the box by bouncing laser beams off them.",
    ),
    #[cfg(feature = "bridges")]
    GameInfo::of::<bridges::Bridges>(
        "Bridge-placing puzzle",
        "Connect all the islands with a network of bridges.",
    ),
    #[cfg(feature = "cube")]
    GameInfo::of::<cube::Cube>(
        "Rolling cube puzzle",
        "Pick up all the blue squares by rolling the cube over them.",
    ),
    #[cfg(feature = "dominosa")]
    GameInfo::of::<dominosa::Dominosa>(
        "Domino tiling puzzle",
        "Tile the rectangle with a full set of dominoes.",
    ),
    #[cfg(feature = "fifteen")]
    GameInfo::of::<fifteen::Fifteen>(
        "Sliding block puzzle",
        "Slide the tiles around to arrange them into order.",
    ),
    #[cfg(feature = "filling")]
    GameInfo::of::<filling::Filling>(
        "Polyomino puzzle",
        "Mark every square with the area of its containing region.",
    ),
    #[cfg(feature = "flip")]
    GameInfo::of::<flip::Flip>(
        "Tile inversion puzzle",
        "Flip groups of squares to light them all up at once.",
    ),
    #[cfg(feature = "flood")]
    GameInfo::of::<flood::Flood>(
        "Flood-filling puzzle",
        "Turn the grid the same colour in as few flood fills as possible.",
    ),
    #[cfg(feature = "galaxies")]
    GameInfo::of::<galaxies::Galaxies>(
        "Symmetric polyomino puzzle",
        "Divide the grid into rotationally symmetric regions each centred on a dot.",
    ),
    #[cfg(feature = "guess")]
    GameInfo::of::<guess::Guess>(
        "Combination-guessing puzzle",
        "Guess the hidden combination of colours.",
    ),
    #[cfg(feature = "inertia")]
    GameInfo::of::<inertia::Inertia>(
        "Gem-collecting puzzle",
        "Collect all the gems without running into any of the mines.",
    ),
    #[cfg(feature = "keen")]
    GameInfo::of::<keen::Keen>(
        "Arithmetic Latin square puzzle",
        "Complete the latin square in accordance with the arithmetic clues.",
    ),
    #[cfg(feature = "lightup")]
    GameInfo::of::<lightup::LightUp>(
        "Light-bulb placing puzzle",
        "Place bulbs to light up all the squares.",
    ),
    #[cfg(feature = "loopy")]
    GameInfo::of::<loopy::Loopy>(
        "Loop-drawing puzzle",
        "Draw a single closed loop, given clues about number of adjacent edges.",
    ),
    #[cfg(feature = "magnets")]
    GameInfo::of::<magnets::Magnets>(
        "Magnet-placing puzzle",
        "Place magnets to satisfy the clues and avoid like poles touching.",
    ),
    #[cfg(feature = "map")]
    GameInfo::of::<map::Map>(
        "Map-colouring puzzle",
        "Colour the map so that adjacent regions are never the same colour.",
    ),
    #[cfg(feature = "mosaic")]
    GameInfo::of::<mosaic::Mosaic>(
        "Grid-filling puzzle",
        "Fill in the grid given clues about number of nearby black squares.",
    ),
    #[cfg(feature = "net")]
    GameInfo::of::<net::Net>(
        "Network jigsaw puzzle",
        "Rotate each tile to reassemble the network.",
    ),
    #[cfg(feature = "netslide")]
    GameInfo::of::<netslide::Netslide>(
        "Toroidal sliding network puzzle",
        "Slide a row at a time to reassemble the network.",
    ),
    #[cfg(feature = "palisade")]
    GameInfo::of::<palisade::Palisade>(
        "Grid-division puzzle",
        "Divide the grid into equal-sized areas in accordance with the clues.",
    ),
    #[cfg(feature = "pattern")]
    GameInfo::of::<pattern::Pattern>(
        "Pattern puzzle",
        "Fill in the pattern in the grid, given only the lengths of runs of black squares.",
    ),
    #[cfg(feature = "pearl")]
    GameInfo::of::<pearl::Pearl>(
        "Loop-drawing puzzle",
        "Draw a single closed loop, given clues about corner and straight squares.",
    ),
    #[cfg(feature = "pegs")]
    GameInfo::of::<pegs::Pegs>(
        "Peg solitaire puzzle",
        "Jump pegs over each other to remove all but one.",
    ),
    #[cfg(feature = "range")]
    GameInfo::of::<range::Range>(
        "Visible-distance puzzle",
        "Place black squares to limit the visible distance from each numbered cell.",
    ),
    #[cfg(feature = "rect")]
    GameInfo::of::<rect::Rectangles>(
        "Rectangles puzzle",
        "Divide the grid into rectangles with areas equal to the numbers.",
    ),
    #[cfg(feature = "samegame")]
    GameInfo::of::<samegame::SameGame>(
        "Block-clearing puzzle",
        "Clear the grid by removing touching groups of the same colour squares.",
    ),
    #[cfg(feature = "signpost")]
    GameInfo::of::<signpost::Signpost>(
        "Square-connecting puzzle",
        "Connect the squares into a path following the arrows.",
    ),
    #[cfg(feature = "singles")]
    GameInfo::of::<singles::Singles>(
        "Number-removing puzzle",
        "Black out the right set of duplicate numbers.",
    ),
    #[cfg(feature = "sixteen")]
    GameInfo::of::<sixteen::Sixteen>(
        "Toroidal sliding block puzzle",
        "Slide a row at a time to arrange the tiles into order.",
    ),
    #[cfg(feature = "slant")]
    GameInfo::of::<slant::Slant>(
        "Maze-drawing puzzle",
        "Draw a maze of slanting lines that matches the clues.",
    ),
    #[cfg(feature = "solo")]
    GameInfo::of::<solo::Solo>(
        "Number placement puzzle",
        "Fill in the grid so that each row, column and square block contains one of every digit.",
    ),
    #[cfg(feature = "tents")]
    GameInfo::of::<tents::Tents>("Tent-placing puzzle", "Place a tent next to each tree."),
    #[cfg(feature = "towers")]
    GameInfo::of::<towers::Towers>(
        "Tower-placing Latin square puzzle",
        "Complete the latin square of towers in accordance with the clues.",
    ),
    #[cfg(feature = "tracks")]
    GameInfo::of::<tracks::Tracks>(
        "Path-finding railway track puzzle",
        "Fill in the railway track according to the clues.",
    ),
    #[cfg(feature = "twiddle")]
    GameInfo::of::<twiddle::Twiddle>(
        "Rotational sliding block puzzle",
        "Rotate the tiles around themselves to arrange them into order.",
    ),
    #[cfg(feature = "undead")]
    GameInfo::of::<undead::Undead>(
        "Monster-placing puzzle",
        "Place ghosts, vampires and zombies so that the right \
         numbers of them can be seen in mirrors.",
    ),
    #[cfg(feature = "unequal")]
    GameInfo::of::<unequal::Unequal>(
        "Latin square puzzle",
        "Complete the latin square in accordance with the > signs.",
    ),
    #[cfg(feature = "unruly")]
    GameInfo::of::<unruly::Unruly>(
        "Black and white grid puzzle",
        "Fill in the black and white grid to avoid runs of three.",
    ),
    #[cfg(feature = "untangle")]
    GameInfo::of::<untangle::Untangle>(
        "Planar graph layout puzzle",
        "Reposition the points so that the lines do not cross.",
    ),
];

/// The game with this name (as in save files), if it is built in.
#[must_use]
pub fn find(name: &str) -> Option<&'static GameInfo> {
    GAMES.iter().find(|g| g.name == name)
}
