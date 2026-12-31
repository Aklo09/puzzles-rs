//! The tables of the spectre tiling, which a script made from the ones in
//! `third_party/puzzles-c/spectre-tables-auto.h` and `spectre-tables-manual.h` (upstream
//! 616da16).

use super::Hex::{self, D, F, G, J, L, P, S, X, Y};
use super::Step::{self, Inside as In, Outside as Out};

/// What a hexagon consists of.
pub(super) struct Tables {
    /// The smaller hexagons.
    pub(super) children: &'static [Hex],
    /// What is beyond each edge of the smaller hexagons.
    pub(super) hex_steps: &'static [[Step; 6]],
    /// The smaller hexagons along each edge, and which of their edges is there.
    pub(super) hexes_at: [&'static [(u8, u8)]; 6],
    /// What is beyond each edge of the spectres.
    pub(super) spectre_steps: &'static [[Step; 14]],
    /// Where a step through each part of an edge leads. That is outside again if a spectre
    /// has a narrow piece there.
    pub(super) spectres_at: [&'static [Step]; 6],
    /// The larger hexagons that this can be in, and at which place.
    pub(super) parents: &'static [(Hex, u8)],
}

pub(super) const fn tables(of: Hex) -> &'static Tables {
    match of {
        G => &TABLES_G,
        D => &TABLES_D,
        J => &TABLES_J,
        L => &TABLES_L,
        X => &TABLES_X,
        P => &TABLES_P,
        S => &TABLES_S,
        F => &TABLES_F,
        Y => &TABLES_Y,
    }
}

#[rustfmt::skip]
const TABLES_G: Tables = Tables {
    children: &[F, X, G, S, P, D, J],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(2, 0), Out(1, 2), Out(1, 1)],
        [In(0, 2), In(3, 4), Out(3, 1), Out(3, 0), Out(2, 2), Out(2, 1)],
        [Out(1, 0), Out(0, 1), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 2), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 0), Out(5, 1), Out(5, 0), Out(4, 4)],
        [In(3, 1), In(2, 3), In(4, 0), Out(4, 3), Out(4, 2), In(6, 1)],
        [In(3, 2), In(5, 5), Out(4, 1), Out(4, 0), Out(3, 4), Out(3, 3)],
    ],
    hexes_at: [
        &[(4, 2), (2, 1)],
        &[(2, 0), (0, 5), (0, 4)],
        &[(0, 3), (1, 5), (1, 4)],
        &[(1, 3), (1, 2), (3, 3), (6, 5), (6, 4)],
        &[(6, 3), (6, 2), (5, 4), (5, 3), (4, 5)],
        &[(4, 4), (4, 3)],
    ],
    spectre_steps: &[
        [
            Out(2, 2), Out(2, 1), Out(2, 0), Out(1, 2), Out(1, 1), Out(1, 0), Out(0, 2),
            Out(0, 1), Out(0, 0), Out(5, 2), In(1, 7), In(1, 6), In(1, 5), In(1, 4),
        ],
        [
            Out(4, 1), Out(4, 0), Out(3, 1), Out(3, 0), In(0, 13), In(0, 12), In(0, 11),
            In(0, 10), Out(5, 1), Out(5, 0), Out(4, 5), Out(4, 4), Out(4, 3), Out(4, 2),
        ],
    ],
    spectres_at: [
        &[In(0, 8), In(0, 7), In(0, 6)],
        &[In(0, 5), In(0, 4), In(0, 3)],
        &[In(0, 2), In(0, 1), In(0, 0)],
        &[In(1, 3), In(1, 2)],
        &[In(1, 1), In(1, 0), In(1, 13), In(1, 12), In(1, 11), In(1, 10)],
        &[In(1, 9), In(1, 8), In(0, 9)],
    ],
    parents: &[
        (G, 2), (D, 2), (J, 2), (L, 2), (X, 2), (P, 2), (S, 2), (F, 2),
        (Y, 2),
    ],
};

#[rustfmt::skip]
const TABLES_D: Tables = Tables {
    children: &[F, P, G, S, X, D, F, X],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(1, 3), Out(1, 2), Out(1, 1)],
        [In(0, 2), In(3, 4), Out(3, 0), Out(2, 1), Out(2, 0), Out(1, 4)],
        [Out(1, 0), Out(0, 2), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 1), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 1), Out(0, 0), Out(5, 4), Out(5, 3)],
        [In(3, 1), In(2, 3), In(4, 0), Out(5, 2), In(7, 1), In(6, 1)],
        [In(3, 2), In(5, 5), In(7, 0), Out(4, 0), Out(3, 3), Out(3, 2)],
        [In(6, 2), In(5, 4), Out(5, 1), Out(5, 0), Out(4, 2), Out(4, 1)],
    ],
    hexes_at: [
        &[(4, 3), (4, 2), (2, 1)],
        &[(2, 0), (0, 5), (0, 4), (0, 3), (1, 5)],
        &[(1, 4), (1, 3)],
        &[(1, 2), (3, 3), (6, 5), (6, 4)],
        &[(6, 3), (7, 5), (7, 4)],
        &[(7, 3), (7, 2), (5, 3), (4, 5), (4, 4)],
    ],
    spectre_steps: &[
        [
            Out(3, 0), Out(2, 2), Out(2, 1), Out(2, 0), Out(1, 1), Out(1, 0), Out(0, 1),
            Out(0, 0), Out(5, 1), Out(5, 0), Out(4, 2), Out(4, 1), Out(4, 0), Out(3, 1),
        ],
    ],
    spectres_at: [
        &[In(0, 7), In(0, 6)],
        &[In(0, 5), In(0, 4)],
        &[In(0, 3), In(0, 2), In(0, 1)],
        &[In(0, 0), In(0, 13)],
        &[In(0, 12), In(0, 11), In(0, 10)],
        &[In(0, 9), In(0, 8)],
    ],
    parents: &[
        (G, 5), (D, 5), (J, 5), (L, 5), (X, 5), (P, 5), (S, 5), (F, 5),
        (Y, 5),
    ],
};

#[rustfmt::skip]
const TABLES_J: Tables = Tables {
    children: &[F, P, G, S, Y, D, F, P],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(1, 3), Out(1, 2), Out(1, 1)],
        [In(0, 2), In(3, 4), Out(3, 0), Out(2, 1), Out(2, 0), Out(1, 4)],
        [Out(1, 0), Out(0, 1), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 1), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 0), Out(5, 4), Out(5, 3), Out(5, 2)],
        [In(3, 1), In(2, 3), In(4, 0), Out(5, 1), In(7, 1), In(6, 1)],
        [In(3, 2), In(5, 5), In(7, 0), Out(3, 4), Out(3, 3), Out(3, 2)],
        [In(6, 2), In(5, 4), Out(5, 0), Out(4, 1), Out(4, 0), Out(3, 5)],
    ],
    hexes_at: [
        &[(4, 2), (2, 1)],
        &[(2, 0), (0, 5), (0, 4), (0, 3), (1, 5)],
        &[(1, 4), (1, 3)],
        &[(1, 2), (3, 3), (6, 5), (6, 4), (6, 3), (7, 5)],
        &[(7, 4), (7, 3)],
        &[(7, 2), (5, 3), (4, 5), (4, 4), (4, 3)],
    ],
    spectre_steps: &[
        [
            Out(3, 0), Out(2, 2), Out(2, 1), Out(2, 0), Out(1, 1), Out(1, 0), Out(0, 2),
            Out(0, 1), Out(0, 0), Out(5, 1), Out(5, 0), Out(4, 2), Out(4, 1), Out(4, 0),
        ],
    ],
    spectres_at: [
        &[In(0, 8), In(0, 7), In(0, 6)],
        &[In(0, 5), In(0, 4)],
        &[In(0, 3), In(0, 2), In(0, 1)],
        &[In(0, 0)],
        &[In(0, 13), In(0, 12), In(0, 11)],
        &[In(0, 10), In(0, 9)],
    ],
    parents: &[(G, 6)],
};

#[rustfmt::skip]
const TABLES_L: Tables = Tables {
    children: &[F, P, G, S, Y, D, F, X],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(1, 3), Out(1, 2), Out(1, 1)],
        [In(0, 2), In(3, 4), Out(3, 0), Out(2, 1), Out(2, 0), Out(1, 4)],
        [Out(1, 0), Out(0, 1), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 1), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 0), Out(5, 5), Out(5, 4), Out(5, 3)],
        [In(3, 1), In(2, 3), In(4, 0), Out(5, 2), In(7, 1), In(6, 1)],
        [In(3, 2), In(5, 5), In(7, 0), Out(4, 0), Out(3, 3), Out(3, 2)],
        [In(6, 2), In(5, 4), Out(5, 1), Out(5, 0), Out(4, 2), Out(4, 1)],
    ],
    hexes_at: [
        &[(4, 2), (2, 1)],
        &[(2, 0), (0, 5), (0, 4), (0, 3), (1, 5)],
        &[(1, 4), (1, 3)],
        &[(1, 2), (3, 3), (6, 5), (6, 4)],
        &[(6, 3), (7, 5), (7, 4)],
        &[(7, 3), (7, 2), (5, 3), (4, 5), (4, 4), (4, 3)],
    ],
    spectre_steps: &[
        [
            Out(3, 0), Out(2, 2), Out(2, 1), Out(2, 0), Out(1, 1), Out(1, 0), Out(0, 2),
            Out(0, 1), Out(0, 0), Out(5, 0), Out(4, 2), Out(4, 1), Out(4, 0), Out(3, 1),
        ],
    ],
    spectres_at: [
        &[In(0, 8), In(0, 7), In(0, 6)],
        &[In(0, 5), In(0, 4)],
        &[In(0, 3), In(0, 2), In(0, 1)],
        &[In(0, 0), In(0, 13)],
        &[In(0, 12), In(0, 11), In(0, 10)],
        &[In(0, 9)],
    ],
    parents: &[(S, 0)],
};

#[rustfmt::skip]
const TABLES_X: Tables = Tables {
    children: &[F, Y, G, S, Y, D, F, P],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(2, 0), Out(1, 2), Out(1, 1)],
        [In(0, 2), In(3, 4), Out(3, 0), Out(2, 3), Out(2, 2), Out(2, 1)],
        [Out(1, 0), Out(0, 1), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 1), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 0), Out(5, 4), Out(5, 3), Out(5, 2)],
        [In(3, 1), In(2, 3), In(4, 0), Out(5, 1), In(7, 1), In(6, 1)],
        [In(3, 2), In(5, 5), In(7, 0), Out(3, 4), Out(3, 3), Out(3, 2)],
        [In(6, 2), In(5, 4), Out(5, 0), Out(4, 1), Out(4, 0), Out(3, 5)],
    ],
    hexes_at: [
        &[(4, 2), (2, 1)],
        &[(2, 0), (0, 5), (0, 4)],
        &[(0, 3), (1, 5), (1, 4), (1, 3)],
        &[(1, 2), (3, 3), (6, 5), (6, 4), (6, 3), (7, 5)],
        &[(7, 4), (7, 3)],
        &[(7, 2), (5, 3), (4, 5), (4, 4), (4, 3)],
    ],
    spectre_steps: &[
        [
            Out(3, 0), Out(2, 1), Out(2, 0), Out(1, 2), Out(1, 1), Out(1, 0), Out(0, 2),
            Out(0, 1), Out(0, 0), Out(5, 1), Out(5, 0), Out(4, 2), Out(4, 1), Out(4, 0),
        ],
    ],
    spectres_at: [
        &[In(0, 8), In(0, 7), In(0, 6)],
        &[In(0, 5), In(0, 4), In(0, 3)],
        &[In(0, 2), In(0, 1)],
        &[In(0, 0)],
        &[In(0, 13), In(0, 12), In(0, 11)],
        &[In(0, 10), In(0, 9)],
    ],
    parents: &[(G, 1), (D, 4), (D, 7), (L, 7), (P, 7), (S, 4), (S, 7)],
};

#[rustfmt::skip]
const TABLES_P: Tables = Tables {
    children: &[F, Y, G, S, Y, D, F, X],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(2, 0), Out(1, 2), Out(1, 1)],
        [In(0, 2), In(3, 4), Out(3, 0), Out(2, 3), Out(2, 2), Out(2, 1)],
        [Out(1, 0), Out(0, 1), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 1), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 0), Out(5, 5), Out(5, 4), Out(5, 3)],
        [In(3, 1), In(2, 3), In(4, 0), Out(5, 2), In(7, 1), In(6, 1)],
        [In(3, 2), In(5, 5), In(7, 0), Out(4, 0), Out(3, 3), Out(3, 2)],
        [In(6, 2), In(5, 4), Out(5, 1), Out(5, 0), Out(4, 2), Out(4, 1)],
    ],
    hexes_at: [
        &[(4, 2), (2, 1)],
        &[(2, 0), (0, 5), (0, 4)],
        &[(0, 3), (1, 5), (1, 4), (1, 3)],
        &[(1, 2), (3, 3), (6, 5), (6, 4)],
        &[(6, 3), (7, 5), (7, 4)],
        &[(7, 3), (7, 2), (5, 3), (4, 5), (4, 4), (4, 3)],
    ],
    spectre_steps: &[
        [
            Out(3, 0), Out(2, 1), Out(2, 0), Out(1, 2), Out(1, 1), Out(1, 0), Out(0, 2),
            Out(0, 1), Out(0, 0), Out(5, 0), Out(4, 2), Out(4, 1), Out(4, 0), Out(3, 1),
        ],
    ],
    spectres_at: [
        &[In(0, 8), In(0, 7), In(0, 6)],
        &[In(0, 5), In(0, 4), In(0, 3)],
        &[In(0, 2), In(0, 1)],
        &[In(0, 0), In(0, 13)],
        &[In(0, 12), In(0, 11), In(0, 10)],
        &[In(0, 9)],
    ],
    parents: &[(G, 4), (D, 1), (J, 1), (J, 7), (L, 1), (X, 7), (S, 1), (F, 1)],
};

#[rustfmt::skip]
const TABLES_S: Tables = Tables {
    children: &[L, P, G, S, X, D, F, X],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(1, 1), Out(1, 0), Out(0, 4)],
        [In(0, 2), In(3, 4), Out(3, 0), Out(2, 1), Out(2, 0), Out(1, 2)],
        [Out(0, 3), Out(0, 2), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 1), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 1), Out(0, 0), Out(5, 4), Out(5, 3)],
        [In(3, 1), In(2, 3), In(4, 0), Out(5, 2), In(7, 1), In(6, 1)],
        [In(3, 2), In(5, 5), In(7, 0), Out(4, 0), Out(3, 3), Out(3, 2)],
        [In(6, 2), In(5, 4), Out(5, 1), Out(5, 0), Out(4, 2), Out(4, 1)],
    ],
    hexes_at: [
        &[(4, 3), (4, 2), (2, 1), (2, 0), (0, 5)],
        &[(0, 4), (0, 3), (1, 5)],
        &[(1, 4), (1, 3)],
        &[(1, 2), (3, 3), (6, 5), (6, 4)],
        &[(6, 3), (7, 5), (7, 4)],
        &[(7, 3), (7, 2), (5, 3), (4, 5), (4, 4)],
    ],
    spectre_steps: &[
        [
            Out(3, 0), Out(2, 2), Out(2, 1), Out(2, 0), Out(0, 3), Out(0, 2), Out(0, 1),
            Out(0, 0), Out(5, 1), Out(5, 0), Out(4, 2), Out(4, 1), Out(4, 0), Out(3, 1),
        ],
    ],
    spectres_at: [
        &[In(0, 7), In(0, 6), In(0, 5), In(0, 4), Out(1, 1), Out(1, 0)],
        &[Out(0, 5), Out(0, 4)],
        &[In(0, 3), In(0, 2), In(0, 1)],
        &[In(0, 0), In(0, 13)],
        &[In(0, 12), In(0, 11), In(0, 10)],
        &[In(0, 9), In(0, 8)],
    ],
    parents: &[
        (G, 3), (D, 3), (J, 3), (L, 3), (X, 3), (P, 3), (S, 3), (F, 3),
        (Y, 3),
    ],
};

#[rustfmt::skip]
const TABLES_F: Tables = Tables {
    children: &[F, P, G, S, Y, D, F, Y],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(1, 3), Out(1, 2), Out(1, 1)],
        [In(0, 2), In(3, 4), Out(3, 0), Out(2, 1), Out(2, 0), Out(1, 4)],
        [Out(1, 0), Out(0, 1), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 1), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 0), Out(5, 4), Out(5, 3), Out(5, 2)],
        [In(3, 1), In(2, 3), In(4, 0), Out(5, 1), In(7, 1), In(6, 1)],
        [In(3, 2), In(5, 5), In(7, 0), Out(4, 0), Out(3, 3), Out(3, 2)],
        [In(6, 2), In(5, 4), Out(5, 0), Out(4, 3), Out(4, 2), Out(4, 1)],
    ],
    hexes_at: [
        &[(4, 2), (2, 1)],
        &[(2, 0), (0, 5), (0, 4), (0, 3), (1, 5)],
        &[(1, 4), (1, 3)],
        &[(1, 2), (3, 3), (6, 5), (6, 4)],
        &[(6, 3), (7, 5), (7, 4), (7, 3)],
        &[(7, 2), (5, 3), (4, 5), (4, 4), (4, 3)],
    ],
    spectre_steps: &[
        [
            Out(3, 0), Out(2, 2), Out(2, 1), Out(2, 0), Out(1, 1), Out(1, 0), Out(0, 2),
            Out(0, 1), Out(0, 0), Out(5, 1), Out(5, 0), Out(4, 1), Out(4, 0), Out(3, 1),
        ],
    ],
    spectres_at: [
        &[In(0, 8), In(0, 7), In(0, 6)],
        &[In(0, 5), In(0, 4)],
        &[In(0, 3), In(0, 2), In(0, 1)],
        &[In(0, 0), In(0, 13)],
        &[In(0, 12), In(0, 11)],
        &[In(0, 10), In(0, 9)],
    ],
    parents: &[
        (G, 0), (D, 0), (D, 6), (J, 0), (J, 6), (L, 0), (L, 6), (X, 0),
        (X, 6), (P, 0), (P, 6), (S, 6), (F, 0), (F, 6), (Y, 0), (Y, 6),
    ],
};

#[rustfmt::skip]
const TABLES_Y: Tables = Tables {
    children: &[F, Y, G, S, Y, D, F, Y],
    hex_steps: &[
        [In(2, 5), In(3, 5), In(1, 0), Out(2, 0), Out(1, 2), Out(1, 1)],
        [In(0, 2), In(3, 4), Out(3, 0), Out(2, 3), Out(2, 2), Out(2, 1)],
        [Out(1, 0), Out(0, 1), In(4, 1), In(5, 1), In(3, 0), In(0, 0)],
        [In(2, 4), In(5, 0), In(6, 0), Out(3, 1), In(1, 1), In(0, 1)],
        [In(5, 2), In(2, 2), Out(0, 0), Out(5, 4), Out(5, 3), Out(5, 2)],
        [In(3, 1), In(2, 3), In(4, 0), Out(5, 1), In(7, 1), In(6, 1)],
        [In(3, 2), In(5, 5), In(7, 0), Out(4, 0), Out(3, 3), Out(3, 2)],
        [In(6, 2), In(5, 4), Out(5, 0), Out(4, 3), Out(4, 2), Out(4, 1)],
    ],
    hexes_at: [
        &[(4, 2), (2, 1)],
        &[(2, 0), (0, 5), (0, 4)],
        &[(0, 3), (1, 5), (1, 4), (1, 3)],
        &[(1, 2), (3, 3), (6, 5), (6, 4)],
        &[(6, 3), (7, 5), (7, 4), (7, 3)],
        &[(7, 2), (5, 3), (4, 5), (4, 4), (4, 3)],
    ],
    spectre_steps: &[
        [
            Out(3, 0), Out(2, 1), Out(2, 0), Out(1, 2), Out(1, 1), Out(1, 0), Out(0, 2),
            Out(0, 1), Out(0, 0), Out(5, 1), Out(5, 0), Out(4, 1), Out(4, 0), Out(3, 1),
        ],
    ],
    spectres_at: [
        &[In(0, 8), In(0, 7), In(0, 6)],
        &[In(0, 5), In(0, 4), In(0, 3)],
        &[In(0, 2), In(0, 1)],
        &[In(0, 0), In(0, 13)],
        &[In(0, 12), In(0, 11)],
        &[In(0, 10), In(0, 9)],
    ],
    parents: &[
        (J, 4), (L, 4), (X, 1), (X, 4), (P, 1), (P, 4), (F, 4), (F, 7),
        (Y, 1), (Y, 4), (Y, 7),
    ],
};

/// The hexagons that a spectre can be in, and which of their spectres it is.
#[rustfmt::skip]
pub(super) const SPECTRES: [(Hex, u8); 10] = [
    (G, 0), (G, 1), (D, 0), (J, 0), (L, 0), (X, 0), (P, 0), (S, 0), (F, 0), (Y, 0),
];
