//! The blocks that the grid is divided into, with their clues, and how descriptions
//! write them.

use std::fmt::Write as _;

use puzzles_core::dsf::MinDsf;
use puzzles_core::latin::Digit;
use puzzles_core::parse::{atoi, scan_long, skip_digits};

/// What is done with the numbers in a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Op {
    #[doc(alias = "C_ADD")]
    Add,
    #[doc(alias = "C_MUL")]
    Mul,
    /// The lower number is taken from the higher. Only for two squares.
    #[doc(alias = "C_SUB")]
    Sub,
    /// The higher number is divided by the lower. Only for two squares.
    #[doc(alias = "C_DIV")]
    Div,
}

impl Op {
    /// What the numbers of a block give, or `None` if that is too much to count.
    ///
    /// A division with a remainder gives 0.
    pub(super) fn result(self, numbers: &[Digit]) -> Option<u64> {
        let mut values = numbers.iter().map(|&number| u64::from(number));
        match (self, numbers) {
            (Self::Add, _) => Some(values.sum()),
            (Self::Mul, _) => values.try_fold(1_u64, u64::checked_mul),
            (Self::Sub, &[a, b]) => Some(u64::from(a.abs_diff(b))),
            (Self::Div, &[a, b]) => {
                let (high, low) = (a.max(b), a.min(b));
                let is_whole = high.checked_rem(low) == Some(0);
                Some(if is_whole { u64::from(high / low) } else { 0 })
            }
            (Self::Sub | Self::Div, _) => None,
        }
    }

    /// The letter in descriptions.
    const fn letter(self) -> char {
        match self {
            Self::Add => 'a',
            Self::Mul => 'm',
            Self::Sub => 's',
            Self::Div => 'd',
        }
    }
}

/// What the numbers in a block have to give.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Clue {
    pub op: Op,
    pub value: u64,
}

/// Squares that belong together.
#[derive(Clone, Debug)]
pub(super) struct Block {
    /// The indices of the squares, in ascending order. There is at least one.
    pub squares: Vec<usize>,
    /// `None` if the description has none, which generated ones always do.
    #[doc(alias = "C_NO_CLUE")]
    pub clue: Option<Clue>,
}

/// The grid, divided into blocks.
#[derive(Clone, Debug)]
#[doc(alias = "clues")]
pub(super) struct Blocks {
    /// Rows and columns.
    pub size: usize,
    /// In the order of their first squares.
    pub list: Vec<Block>,
    /// For each square, the index of its block.
    pub of: Vec<usize>,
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

impl Blocks {
    /// Makes blocks without clues.
    pub(super) fn new(size: usize, sets: &mut MinDsf) -> Self {
        let mut list: Vec<Block> = Vec::new();
        let mut of = Vec::with_capacity(size * size);
        for square in 0..size * size {
            let first = sets.min_element(square);
            if first == square {
                of.push(list.len());
                list.push(Block {
                    squares: vec![square],
                    clue: None,
                });
            } else {
                let block = of[first];
                of.push(block);
                list[block].squares.push(square);
            }
        }
        Self { size, list, of }
    }

    /// Every square on its own.
    pub(super) fn single(size: usize) -> Self {
        Self::new(size, &mut MinDsf::new(size * size))
    }

    /// Reads the blocks and their clues from a description.
    pub(super) fn parse(size: usize, desc: &str) -> Result<Self, &'static str> {
        let (mut sets, rest) = parse_structure(size, desc.as_bytes())?;
        let mut blocks = Self::new(size, &mut sets);
        let mut rest = rest
            .strip_prefix(b",")
            .ok_or("Expected ',' after block structure description")?;
        for block in &mut blocks.list {
            let (&letter, after) = rest
                .split_first()
                .ok_or("Too few clues for block structure")?;
            rest = after;
            let op = match letter {
                b'a' => Op::Add,
                b'm' => Op::Mul,
                b's' | b'd' if block.squares.len() != 2 => {
                    return Err("Subtraction and division blocks must have area 2");
                }
                b's' => Op::Sub,
                b'd' => Op::Div,
                b'n' => continue,
                _ => return Err("Unrecognised clue type"),
            };
            // Without a number it is 0, as nothing but a letter can come next.
            let value = scan_long(rest).map_or(0, |(value, _)| value.unsigned_abs());
            rest = skip_digits(rest);
            block.clue = Some(Clue { op, value });
        }
        if rest.is_empty() {
            Ok(blocks)
        } else {
            Err("Too many clues for block structure")
        }
    }

    /// Writes the blocks and their clues as a description.
    #[doc(alias = "encode_block_structure")]
    pub(super) fn encode(&self) -> String {
        // The lines without an edge before each edge, and before the end.
        let mut runs = vec![0_u8];
        for line in 0..line_count(self.size) {
            let (a, b) = beside_line(self.size, line);
            match runs.last_mut() {
                Some(run) if self.of[a] == self.of[b] => *run += 1,
                _ => runs.push(0),
            }
        }

        let mut desc = String::new();
        for same in runs.chunk_by(|a, b| a == b) {
            // Generated blocks are too small for runs of more than 25, which would
            // need a `z`.
            let letter = match same[0] {
                0 => '_',
                run => char::from(b'`' + run.min(25)),
            };
            desc.push(letter);
            match same.len() {
                1 => {}
                2 => desc.push(letter),
                count => {
                    let _ = write!(desc, "{count}");
                }
            }
        }
        desc.push(',');
        for block in &self.list {
            match block.clue {
                Some(Clue { op, value }) => {
                    let _ = write!(desc, "{}{value}", op.letter());
                }
                None => desc.push('n'),
            }
        }
        desc
    }
}

/// Reads which squares belong together, up to a comma. Returns the rest too.
#[doc(alias = "parse_block_structure")]
fn parse_structure(size: usize, desc: &[u8]) -> Result<(MinDsf, &[u8]), &'static str> {
    const TOO_MUCH: &str = "Too much data in block structure specification";
    let lines = line_count(size);
    let mut sets = MinDsf::new(size * size);
    let mut rest = desc;
    let mut line = 0;
    let (mut run, mut repeats) = (0, 0);
    while let Some((&c, after)) = rest.split_first() {
        if repeats > 0 {
            repeats -= 1;
        } else {
            run = match c {
                b',' => break,
                b'_' => 0,
                b'a'..=b'z' => c - b'`',
                _ => return Err("Invalid character in game description"),
            };
            rest = after;
            if rest.first().is_some_and(u8::is_ascii_digit) {
                repeats = atoi(rest).saturating_sub(1);
                rest = skip_digits(rest);
            }
        }
        for _ in 0..run {
            if line >= lines {
                return Err(TOO_MUCH);
            }
            let (a, b) = beside_line(size, line);
            sets.union(a, b);
            line += 1;
        }
        // C leaves out the edge after a `y`, though its encoder means to do so after
        // a `z`.
        if run != 25 {
            line += 1;
            if line > lines + 1 {
                return Err(TOO_MUCH);
            }
        }
    }
    // With an edge after the last line.
    if line == lines + 1 {
        Ok((sets, rest))
    } else {
        Err("Not enough data in block structure specification")
    }
}
