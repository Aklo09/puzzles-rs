//! Raw declarations of the C functions and safe wrappers around them, one
//! submodule per upstream C file.

// The workspace denies `unsafe_code`; this module (and its submodules) is
// the one place allowed to opt out, because calling C is unavoidably
// unsafe. Every `unsafe` block states why its call is sound.
#![allow(unsafe_code, reason = "FFI bindings to the C reference implementation")]

mod collections;
mod divvy;
mod drawing;
mod dsf;
mod findloop;
mod game;
mod latin;
mod laydomino;
mod matching;
mod midend;
mod misc;
mod random;
mod tdq;

pub use collections::{CTree, TreeItem, c_arraysort_by_key, c_combinations};
pub use divvy::c_divvy_rectangle_attempt;
pub use drawing::{
    CRecorder, c_button_class, c_button2label, c_c2diff, c_c2pos, c_move_cursor, c_pos2c,
};
pub use dsf::{CDsf, CDsfKind};
pub use findloop::CFindLoop;
pub use game::{CGame, CMoveResult, CSession, c_mkhighlight};
pub use latin::{
    C_DIFF_AMBIGUOUS, C_DIFF_IMPOSSIBLE, C_DIFF_UNFINISHED, C_MAX_LEVELS, CLatinRules,
    CLatinSolver, CLatinView, CLevels, c_latin_check, c_latin_generate, c_latin_generate_rect,
};
pub use laydomino::c_domino_layout;
pub use matching::{CMatching, c_matching, c_matching_with_scratch};
pub use midend::{CMidend, c_atof, c_format_g, c_identify_game};
pub use misc::{c_bin2hex, c_hex2bin, c_n_times_root_k, c_obfuscate_bitmap, c_shuffle};
pub use random::{CRandom, sha1};
pub use tdq::CTdq;

use std::ffi::c_void;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Held around C calls that create a mid-end: `midend_new` reads the
/// harness's global seed (C's `get_random_seed` interface has nowhere
/// else to put it), and tests run in parallel threads.
static C_GLOBALS: Mutex<()> = Mutex::new(());

fn lock_c_globals() -> MutexGuard<'static, ()> {
    // A panic while holding it leaves nothing half-done in C.
    C_GLOBALS.lock().unwrap_or_else(PoisonError::into_inner)
}

unsafe extern "C" {
    /// `malloc.c`: frees memory the C code allocated (`smalloc`, `dupstr`).
    fn sfree(p: *mut c_void);
}
