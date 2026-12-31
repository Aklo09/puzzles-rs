//! The grid divided into blocks, the cages of Killer puzzles, and how descriptions
//! write them.

use std::fmt::{self, Write as _};

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::latin::Digit;
use puzzles_core::parse::{atoi, skip_digits};

use super::Params;

/// Sets of squares, each square in one set at most.
#[derive(Clone, Debug)]
#[doc(alias = "block_structure")]
pub(super) struct Blocks {
    /// For each square, the index of its block. [`NO_BLOCK`](Self::NO_BLOCK) if it was
    /// removed.
    #[doc(alias = "whichblock")]
    of: Vec<usize>,
    /// The squares of all blocks. Block `b` starts at `b * room`.
    ///
    /// While cages are made, one can get more than `room` squares. As in C, it then
    /// overwrites the next, which decides what later steps do.
    #[doc(alias = "blocks_data")]
    squares: Vec<usize>,
    /// How many squares each block has. As for the squares, there may be some left of
    /// blocks that are gone.
    #[doc(alias = "nr_squares")]
    sizes: Vec<usize>,
    #[doc(alias = "nr_blocks")]
    count: usize,
    /// The most squares in a block.
    #[doc(alias = "max_nr_squares")]
    room: usize,
}

impl Blocks {
    const NO_BLOCK: usize = usize::MAX;

    /// Makes `count` blocks from the index of each square's block.
    ///
    /// A block has its squares in ascending order.
    #[doc(alias = "make_blocks_from_whichblock")]
    pub(super) fn new(of: Vec<usize>, count: usize, room: usize) -> Self {
        let mut blocks = Self {
            squares: vec![0; count * room],
            sizes: vec![0; count],
            count,
            of,
            room,
        };
        for (square, &block) in blocks.of.iter().enumerate() {
            let size = &mut blocks.sizes[block];
            blocks.squares[block * room + *size] = square;
            *size += 1;
        }
        blocks
    }

    /// Makes a block of each set, in the order of their first squares.
    #[doc(alias = "dsf_to_blocks")]
    pub(super) fn from_sets(sets: &mut Dsf, room: usize) -> Self {
        let (of, sizes) = number_sets(sets);
        Self::new(of, sizes.len(), room)
    }

    pub(super) const fn count(&self) -> usize {
        self.count
    }

    pub(super) fn squares(&self, block: usize) -> &[usize] {
        let start = block * self.room;
        let squares = self.squares.get(start..start + self.sizes[block]);
        squares.unwrap_or_default()
    }

    /// The squares of every block.
    pub(super) fn iter(&self) -> impl Iterator<Item = &[usize]> {
        (0..self.count()).map(|block| self.squares(block))
    }

    /// The index of a square's block.
    pub(super) fn of(&self, square: usize) -> usize {
        self.of[square]
    }

    /// Makes two blocks one. It gets the lower index, and the last block the higher.
    #[doc(alias = "merge_blocks")]
    pub(super) fn merge(&mut self, a: usize, b: usize) {
        let (low, high) = (a.min(b), a.max(b));
        self.relabel(high, low);
        self.copy_squares(high, low, self.sizes[low]);
        self.sizes[low] += self.sizes[high];

        let last = self.count() - 1;
        if high != last {
            self.copy_squares(last, high, 0);
            self.relabel(last, high);
            self.sizes[high] = self.sizes[last];
        }
        self.count = last;
    }

    fn relabel(&mut self, block: usize, new: usize) {
        for i in 0..self.squares(block).len() {
            let square = self.squares(block)[i];
            self.of[square] = new;
        }
    }

    /// Copies the squares of a block to another, from the `offset`-th.
    fn copy_squares(&mut self, from: usize, to: usize, offset: usize) {
        let (start, end) = (from * self.room, to * self.room + offset);
        let count = self.sizes[from];
        if start.max(end) + count <= self.squares.len() {
            self.squares.copy_within(start..start + count, end);
        }
    }

    /// Makes a new last block of some, but not all, squares of a block.
    #[doc(alias = "split_block")]
    pub(super) fn split_off(&mut self, squares: &[usize]) {
        let new = self.count;
        for &square in squares {
            self.remove(square);
            self.of[square] = new;
        }
        self.squares.resize(new * self.room, 0);
        self.squares.extend_from_slice(squares);
        self.squares.resize((new + 1) * self.room, 0);
        self.sizes.resize(new, 0);
        self.sizes.push(squares.len());
        self.count = new + 1;
    }

    /// Takes a square out of its block. The others keep their order.
    #[doc(alias = "remove_from_block")]
    pub(super) fn remove(&mut self, square: usize) {
        let block = std::mem::replace(&mut self.of[square], Self::NO_BLOCK);
        if block == Self::NO_BLOCK {
            return;
        }
        let start = block * self.room;
        let squares = &mut self.squares[start..start + self.sizes[block]];
        if let Some(at) = squares.iter().position(|&s| s == square) {
            squares[at..].rotate_left(1);
            self.sizes[block] -= 1;
        }
    }

    /// Writes the lines around the blocks as letters.
    #[doc(alias = "encode_block_structure_desc")]
    fn encode(&self, size: usize, desc: &mut String) {
        let mut run = 0_u8;
        for line in 0..=line_count(size) {
            // There is one more line after the last.
            let is_edge = line == line_count(size) || {
                let (a, b) = beside_line(size, line);
                self.of(a) != self.of(b)
            };
            if is_edge {
                desc.push(if run > 0 { char::from(b'`' + run) } else { '_' });
                run = 0;
            } else {
                run += 1;
                if run > 25 {
                    desc.push('z');
                    run -= 25;
                }
            }
        }
    }
}

/// Numbers the sets from 0, in the order of their first elements. Returns the number of
/// each element's set, and how many elements each set has.
fn number_sets(sets: &mut Dsf) -> (Vec<usize>, Vec<usize>) {
    let mut numbers = vec![None; sets.len()];
    let mut sizes = Vec::new();
    let of = (0..sets.len()).map(|element| {
        *numbers[sets.find(element)].get_or_insert_with(|| {
            sizes.push(sets.set_size(element));
            sizes.len() - 1
        })
    });
    let of = of.collect();
    (of, sizes)
}

/// The two squares on both sides of a line inside the grid.
///
/// The lines between columns come first, row by row, then those between rows, column
/// by column. There are `size * (size - 1)` of each.
const fn beside_line(size: usize, line: usize) -> (usize, usize) {
    let (major, minor) = (line / (size - 1), line % (size - 1));
    if major < size {
        let square = major * size + minor;
        (square, square + 1)
    } else {
        let square = minor * size + major - size;
        (square, square + size)
    }
}

const fn line_count(size: usize) -> usize {
    2 * size * (size - 1)
}

/// Where numbers have to be different.
#[derive(Clone, Debug)]
pub(super) struct Board {
    /// Rows, columns, and numbers.
    #[doc(alias = "cr")]
    pub size: usize,
    /// How many blocks are side by side; `size` in a jigsaw.
    #[doc(alias = "c")]
    pub columns: usize,
    /// How many blocks are above each other; 1 in a jigsaw.
    #[doc(alias = "r")]
    pub rows: usize,
    pub blocks: Blocks,
    /// The diagonals have every number too.
    #[doc(alias = "xtype")]
    pub is_x: bool,
}

/// Which squares have to be different.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum RegionKind {
    Block(usize),
    Row(usize),
    Column(usize),
    /// From the top left.
    #[doc(alias = "diag0")]
    Diagonal,
    /// From the top right.
    #[doc(alias = "diag1")]
    Antidiagonal,
}

impl Board {
    /// A board with blocks of `columns` rows and `rows` columns, or a jigsaw if `blocks`
    /// has others.
    pub(super) fn new(columns: usize, rows: usize, blocks: Option<Blocks>, is_x: bool) -> Self {
        let size = columns * rows;
        let blocks = blocks.unwrap_or_else(|| {
            let squares = (0..size).flat_map(|y| (0..size).map(move |x| (x, y)));
            let of = squares.map(|(x, y)| (y / columns) * columns + x / rows);
            Blocks::new(of.collect(), size, size)
        });
        Self {
            size,
            columns,
            rows,
            blocks,
            is_x,
        }
    }

    pub(super) const fn is_jigsaw(&self) -> bool {
        self.rows == 1
    }

    /// The number of squares.
    pub(super) const fn area(&self) -> usize {
        self.size * self.size
    }

    /// All regions: blocks first, then rows, columns and diagonals.
    pub(super) fn regions(&self) -> impl Iterator<Item = RegionKind> + Clone + use<> {
        let (size, is_x) = (self.size, self.is_x);
        let diagonals = [RegionKind::Diagonal, RegionKind::Antidiagonal];
        (0..size)
            .map(RegionKind::Block)
            .chain((0..size).map(RegionKind::Row))
            .chain((0..size).map(RegionKind::Column))
            .chain(diagonals.into_iter().filter(move |_| is_x))
    }

    /// The squares of a region, in ascending order.
    pub(super) fn squares(&self, region: RegionKind) -> Vec<usize> {
        let size = self.size;
        match region {
            RegionKind::Block(block) => self.blocks.squares(block).to_vec(),
            RegionKind::Row(y) => (0..size).map(|x| y * size + x).collect(),
            RegionKind::Column(x) => (0..size).map(|y| y * size + x).collect(),
            RegionKind::Diagonal => (0..size).map(|i| i * (size + 1)).collect(),
            RegionKind::Antidiagonal => (0..size).map(|i| (i + 1) * (size - 1)).collect(),
        }
    }

    #[doc(alias = "ondiag0")]
    pub(super) const fn is_on_diagonal(&self, square: usize) -> bool {
        square.is_multiple_of(self.size + 1)
    }

    #[doc(alias = "ondiag1")]
    pub(super) const fn is_on_antidiagonal(&self, square: usize) -> bool {
        square.is_multiple_of(self.size - 1) && square > 0 && square < self.area() - 1
    }

    /// Whether a square is on a diagonal that has every number.
    pub(super) const fn is_on_x(&self, square: usize) -> bool {
        self.is_x && (self.is_on_diagonal(square) || self.is_on_antidiagonal(square))
    }

    /// The regions of a square: block, row, column, and the diagonals.
    pub(super) fn regions_of(&self, square: usize) -> impl Iterator<Item = RegionKind> + use<> {
        let on = |is_on: bool, region| (self.is_x && is_on).then_some(region);
        [
            Some(RegionKind::Block(self.blocks.of(square))),
            Some(RegionKind::Row(square / self.size)),
            Some(RegionKind::Column(square % self.size)),
            on(self.is_on_diagonal(square), RegionKind::Diagonal),
            on(self.is_on_antidiagonal(square), RegionKind::Antidiagonal),
        ]
        .into_iter()
        .flatten()
    }

    pub(super) fn contains(&self, region: RegionKind, square: usize) -> bool {
        match region {
            RegionKind::Block(block) => self.blocks.of(square) == block,
            RegionKind::Row(y) => square / self.size == y,
            RegionKind::Column(x) => square % self.size == x,
            RegionKind::Diagonal => self.is_on_diagonal(square),
            RegionKind::Antidiagonal => self.is_on_antidiagonal(square),
        }
    }

    /// Whether two squares are in a region together.
    pub(super) fn are_in_line(&self, a: usize, b: usize) -> bool {
        self.regions_of(a).any(|region| self.contains(region, b))
    }

    /// Where a region is in [`regions`](Self::regions).
    pub(super) const fn index(&self, region: RegionKind) -> usize {
        match region {
            RegionKind::Block(block) => block,
            RegionKind::Row(y) => self.size + y,
            RegionKind::Column(x) => 2 * self.size + x,
            RegionKind::Diagonal => 3 * self.size,
            RegionKind::Antidiagonal => 3 * self.size + 1,
        }
    }

    /// The name of a region in the solver's log.
    pub(super) const fn name(&self, region: RegionKind) -> RegionName<'_> {
        RegionName(self, region)
    }

    /// The column and row of a square in the solver's log, both from 1.
    pub(super) const fn place(&self, square: usize) -> Place {
        Place(square % self.size + 1, square / self.size + 1)
    }
}

/// See [`Board::name`].
#[doc(alias = "blocknames")]
pub(super) struct RegionName<'a>(&'a Board, RegionKind);

impl fmt::Display for RegionName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Self(board, region) = *self;
        match region {
            RegionKind::Block(block) if board.is_jigsaw() => {
                let first = board.blocks.squares(block).first();
                write!(f, "block starting at {}", board.place(*first.unwrap_or(&0)))
            }
            RegionKind::Block(block) => {
                let place = Place(block % board.columns + 1, block / board.columns + 1);
                write!(f, "block {place}")
            }
            RegionKind::Row(y) => write!(f, "row {}", y + 1),
            RegionKind::Column(x) => write!(f, "column {}", x + 1),
            RegionKind::Diagonal => f.write_str("\\-diagonal"),
            RegionKind::Antidiagonal => f.write_str("/-diagonal"),
        }
    }
}

/// See [`Board::place`].
pub(super) struct Place(pub usize, pub usize);

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({},{})", self.0, self.1)
    }
}

/// The cages of a Killer puzzle, each with the sum of its numbers.
#[derive(Clone, Debug)]
pub(super) struct Cages {
    #[doc(alias = "kblocks")]
    pub blocks: Blocks,
    /// The sums, where they are shown: one in each cage, 0 in all other squares.
    ///
    /// A description may have cages without a sum, which have no solution, and more than
    /// one sum in a cage, of which the last counts. C aborts on them.
    #[doc(alias = "kgrid")]
    pub clues: Vec<Digit>,
}

impl Cages {
    /// The sum that the numbers of a cage must have, or 0 if there is none.
    pub(super) fn sum(&self, cage: usize) -> Digit {
        let mut clues = self.blocks.squares(cage).iter().map(|&s| self.clues[s]);
        clues.rfind(|&clue| clue != 0).unwrap_or(0)
    }
}

/// What a description says.
#[derive(Clone, Debug)]
pub(super) struct Description {
    pub board: Board,
    pub cages: Option<Cages>,
    /// The given numbers, row by row, 0 for none.
    pub grid: Vec<Digit>,
}

impl Description {
    /// Reads a description. The parameters must be valid.
    #[doc(alias("spec_to_grid", "validate_desc"))]
    pub(super) fn parse(params: &Params, desc: &str) -> Result<Self, &'static str> {
        let (columns, rows) = (params.columns as usize, params.rows as usize);
        let size = columns * rows;
        let area = size * size;
        let (grid, mut rest) = parse_grid(desc.as_bytes(), size, area)?;

        let mut blocks = None;
        if rows == 1 {
            let desc = rest
                .strip_prefix(b",")
                .ok_or("Expected jigsaw block structure in game description")?;
            let (parsed, after) = parse_blocks(desc, size, size, size)?;
            blocks = Some(parsed);
            rest = after;
        }
        let mut cages = None;
        if params.is_killer {
            let desc = rest
                .strip_prefix(b",")
                .ok_or("Expected killer block structure in game description")?;
            let (blocks, after) = parse_blocks(desc, size, area, 2)?;
            let desc = after
                .strip_prefix(b",")
                .ok_or("Expected killer clue grid in game description")?;
            let (clues, after) = parse_grid(desc, size * area, area)?;
            cages = Some(Cages { blocks, clues });
            rest = after;
        }
        if !rest.is_empty() {
            return Err("Unexpected data at end of game description");
        }
        Ok(Self {
            board: Board::new(columns, rows, blocks, params.is_x),
            cages,
            grid,
        })
    }

    /// A grid without anything in it, whose blocks are rows if it is a jigsaw.
    pub(super) fn empty(params: &Params) -> Self {
        let (columns, rows) = (params.columns as usize, params.rows as usize);
        let board = Board::new(columns, rows, None, params.is_x);
        Self {
            grid: vec![0; board.area()],
            cages: None,
            board,
        }
    }

    #[doc(alias = "encode_puzzle_desc")]
    pub(super) fn encode(&self) -> String {
        let size = self.board.size;
        let mut desc = String::new();
        encode_grid(&self.grid, &mut desc);
        if self.board.is_jigsaw() {
            desc.push(',');
            self.board.blocks.encode(size, &mut desc);
        }
        if let Some(cages) = &self.cages {
            desc.push(',');
            cages.blocks.encode(size, &mut desc);
            desc.push(',');
            encode_grid(&cages.clues, &mut desc);
        }
        desc
    }
}

/// Writes a letter for each run of up to 26 zeros, and `_` between numbers without any.
fn encode_grid(grid: &[Digit], desc: &mut String) {
    let start = desc.len();
    for part in grid.split_inclusive(|&number| number != 0) {
        let number = part.last().filter(|&&number| number != 0);
        let mut run = part.len() - usize::from(number.is_some());
        if run == 0 && desc.len() > start {
            desc.push('_');
        }
        while run > 0 {
            let part = run.min(26);
            desc.push(char::from(b'`' + part as u8));
            run -= part;
        }
        if let Some(number) = number {
            let _ = write!(desc, "{number}");
        }
    }
}

/// Reads `area` numbers from 1 to `max`, up to a comma. Returns the rest too.
///
/// As in C, only the low eight bits of a sum above 255 count. No cage has one.
#[doc(alias = "validate_grid_desc")]
fn parse_grid(desc: &[u8], max: usize, area: usize) -> Result<(Vec<Digit>, &[u8]), &'static str> {
    let mut grid = Vec::with_capacity(area);
    let mut is_too_long = false;
    let mut rest = desc;
    while let Some((&c, after)) = rest.split_first() {
        let whole = std::mem::replace(&mut rest, after);
        let (number, count) = match c {
            b',' => {
                rest = whole;
                break;
            }
            b'_' => continue,
            b'a'..=b'z' => (0, usize::from(c - b'`')),
            b'1'..=b'9' => {
                let number = atoi(whole);
                rest = skip_digits(whole);
                if !(1..=max as i32).contains(&number) {
                    return Err("Out-of-range number in game description");
                }
                (number as Digit, 1)
            }
            _ => return Err("Invalid character in game description"),
        };
        is_too_long |= count > area - grid.len();
        grid.resize(area.min(grid.len() + count), number);
    }
    if is_too_long {
        Err("Too much data to fit in grid")
    } else if grid.len() < area {
        Err("Not enough data to fill grid")
    } else {
        Ok((grid, rest))
    }
}

/// Reads blocks of `least` to `size` squares, from `size` to `most` of them, up to a
/// comma. Returns the rest too.
#[doc(alias = "validate_block_desc")]
fn parse_blocks(
    desc: &[u8],
    size: usize,
    most: usize,
    least: usize,
) -> Result<(Blocks, &[u8]), &'static str> {
    let (mut sets, rest) = parse_structure(desc, size)?;
    let (of, sizes) = number_sets(&mut sets);
    // The first problem counts, square by square.
    let mut found = vec![0; sizes.len()];
    for &block in &of {
        if block >= most {
            return Err("Too many distinct jigsaw blocks");
        }
        found[block] += 1;
        if found[block] > size {
            return Err("A jigsaw block is too big");
        }
    }
    if sizes.len() < size {
        return Err("Not enough distinct jigsaw blocks");
    }
    if sizes.iter().any(|&size| size < least) {
        return Err("A jigsaw block is too small");
    }
    Ok((Blocks::new(of, sizes.len(), size), rest))
}

/// Reads which squares belong together, up to a comma. Returns the rest too.
#[doc(alias = "spec_to_dsf")]
fn parse_structure(desc: &[u8], size: usize) -> Result<(Dsf, &[u8]), &'static str> {
    let lines = line_count(size);
    let mut sets = Dsf::new(size * size);
    let mut line = 0;
    let mut rest = desc;
    while let Some((&c, after)) = rest.split_first() {
        let run = match c {
            b',' => break,
            b'_' => 0,
            b'a'..=b'z' => usize::from(c - b'`'),
            _ => return Err("Invalid character in game description"),
        };
        rest = after;
        for _ in 0..run {
            if line >= lines {
                return Err("Too much data in block structure specification");
            }
            let (a, b) = beside_line(size, line);
            sets.union(a, b);
            line += 1;
        }
        // An edge follows, except after a `z`. That stands for 26 lines here, though
        // the encoder uses it for 25.
        if run != 26 {
            line += 1;
        }
    }
    // With an edge after the last line.
    if line == lines + 1 {
        Ok((sets, rest))
    } else {
        Err("Not enough data in block structure specification")
    }
}
