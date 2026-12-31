//! Bindings to `grid.c` and `loopgen.c`: planar grids, and loops on them. The kinds of grid are numbers, in the order of C's
//! `grid_type`.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};
use std::ptr::{self, NonNull};
use std::slice;

use super::random::RandomStateC;
use super::{CRandom, sfree};

/// C's `GRID_TYPE_MAX`.
const KINDS: c_uint = 19;

/// Opaque `struct grid`.
#[repr(C)]
struct GridC {
    _private: [u8; 0],
}

unsafe extern "C" {
    fn grid_validate_params(kind: c_uint, w: c_int, h: c_int) -> *const c_char;
    fn grid_new_desc(kind: c_uint, w: c_int, h: c_int, rs: *mut RandomStateC) -> *mut c_char;
    fn grid_validate_desc(kind: c_uint, w: c_int, h: c_int, desc: *const c_char) -> *const c_char;
    fn grid_new(kind: c_uint, w: c_int, h: c_int, desc: *const c_char) -> *mut GridC;
    fn grid_free(g: *mut GridC);
    fn grid_compute_size(
        kind: c_uint,
        w: c_int,
        h: c_int,
        tile_size: *mut c_int,
        width: *mut c_int,
        height: *mut c_int,
    );
    fn oracle_grid_dump(g: *const GridC, len: *mut c_int) -> *mut c_int;
    fn oracle_grid_incentre(g: *mut GridC, face: c_int, x: *mut c_int, y: *mut c_int) -> f64;
    fn oracle_grid_nearest_edge(g: *mut GridC, x: c_int, y: c_int) -> c_int;
    fn generate_loop(
        g: *mut GridC,
        board: *mut c_char,
        rs: *mut RandomStateC,
        bias: Option<BiasC>,
        ctx: *mut c_void,
    );
}

/// `loopgen_bias_fn_t`.
type BiasC = unsafe extern "C" fn(*mut c_void, *mut c_char, c_int) -> c_int;

/// Rates the colours of the faces for `CGrid::generate_loop`, given the face that changed.
type Bias<'a> = dyn FnMut(&[u8], usize) -> i32 + 'a;

/// What `call_bias` needs.
struct BiasContext<'a, 'b> {
    bias: &'a mut Bias<'b>,
    faces: usize,
}

/// Calls the Rust function in a `BiasContext`. A panic in it aborts.
unsafe extern "C" fn call_bias(ctx: *mut c_void, board: *mut c_char, face: c_int) -> c_int {
    // SAFETY: `generate_loop` passes on the context that it got, which nothing else uses
    // during the call.
    let ctx = unsafe { &mut *ctx.cast::<BiasContext<'_, '_>>() };
    // SAFETY: the board has a `char` for each face, and C doesn't write to it now.
    let colours = unsafe { slice::from_raw_parts(board.cast::<u8>(), ctx.faces) };
    (ctx.bias)(colours, usize::try_from(face).expect("negative face"))
}

/// C's `grid_validate_params`: the error message, if there is one.
///
/// # Panics
/// If there is no such kind of grid.
#[must_use]
pub fn c_grid_validate_params(kind: u32, w: i32, h: i32) -> Option<String> {
    assert!(kind < KINDS, "no such kind of grid");
    // SAFETY: the kind exists, and C returns NULL or a static string.
    unsafe { message(grid_validate_params(kind, w, h)) }
}

/// C's `grid_new_desc`.
///
/// # Panics
/// If the parameters are invalid.
#[must_use]
pub fn c_grid_new_desc(kind: u32, w: i32, h: i32, rng: &mut CRandom) -> Option<String> {
    assert_eq!(c_grid_validate_params(kind, w, h), None);
    // SAFETY: the parameters are valid, and the rng state is live and exclusively
    // borrowed. C returns NULL or a string that is ours to free, once.
    unsafe {
        let desc = grid_new_desc(kind, w, h, rng.as_mut_ptr());
        let result = message(desc);
        sfree(desc.cast::<c_void>());
        result
    }
}

/// C's `grid_validate_desc`: the error message, if there is one.
///
/// # Panics
/// If the parameters are invalid, or if the description has a NUL. Also if a Penrose or
/// spectre description has less than two characters: C computes a negative length for one,
/// and frees a pointer that it never set for none.
#[must_use]
pub fn c_grid_validate_desc(kind: u32, w: i32, h: i32, desc: Option<&str>) -> Option<String> {
    assert_eq!(c_grid_validate_params(kind, w, h), None);
    assert!(
        !(matches!(kind, 14 | 15 | 17) && desc.is_some_and(|desc| desc.len() < 2)),
        "C aborts on this description"
    );
    let desc = desc.map(|desc| CString::new(desc).expect("description has a NUL"));
    let desc = desc.as_deref().map_or(ptr::null(), CStr::as_ptr);
    // SAFETY: the parameters are valid, and `desc` is NULL or a string that outlives the
    // call. C returns NULL or a static string.
    unsafe { message(grid_validate_desc(kind, w, h, desc)) }
}

/// C's `grid_compute_size`: the tile size, the width and the height.
///
/// # Panics
/// If the parameters are invalid.
#[must_use]
pub fn c_grid_size(kind: u32, w: i32, h: i32) -> (i32, i32, i32) {
    assert_eq!(c_grid_validate_params(kind, w, h), None);
    let (mut tile_size, mut width, mut height) = (0, 0, 0);
    // SAFETY: the kind exists, and the pointers are to live integers.
    unsafe {
        grid_compute_size(
            kind,
            w,
            h,
            &raw mut tile_size,
            &raw mut width,
            &raw mut height,
        );
    }
    (tile_size, width, height)
}

/// Copies a C string.
///
/// # Safety
/// `s` is NULL or points at a string that lives through the call.
unsafe fn message(s: *const c_char) -> Option<String> {
    if s.is_null() {
        return None;
    }
    // SAFETY: as the caller promises.
    let s = unsafe { CStr::from_ptr(s) };
    Some(s.to_str().expect("C returned non-UTF-8").to_owned())
}

/// A C `grid`, freed on drop.
#[derive(Debug)]
pub struct CGrid {
    grid: NonNull<GridC>,
    dump: Vec<i32>,
}

impl CGrid {
    /// C's `grid_new`.
    ///
    /// C aborts or hangs on some descriptions that it calls valid.
    ///
    /// # Panics
    /// If the parameters or the description are invalid.
    #[must_use]
    pub fn new(kind: u32, w: i32, h: i32, desc: Option<&str>) -> Self {
        assert_eq!(c_grid_validate_desc(kind, w, h, desc), None);
        let desc = desc.map(|desc| CString::new(desc).expect("description has a NUL"));
        let desc = desc.as_deref().map_or(ptr::null(), CStr::as_ptr);
        // SAFETY: the parameters and the description are valid, and the string outlives
        // the call.
        let grid = unsafe { grid_new(kind, w, h, desc) };
        let grid = NonNull::new(grid).expect("grid_new returned NULL");
        let mut len = 0;
        // SAFETY: the grid is live. The harness returns an array of `len` integers, which
        // is copied before it is freed, once.
        let dump = unsafe {
            let numbers = oracle_grid_dump(grid.as_ptr(), &raw mut len);
            let len = usize::try_from(len).expect("negative length");
            let dump = slice::from_raw_parts(numbers, len).to_vec();
            sfree(numbers.cast::<c_void>());
            dump
        };
        Self { grid, dump }
    }

    /// All of the grid as numbers, in the order that `grid_harness.c` describes.
    #[must_use]
    pub fn dump(&self) -> &[i32] {
        &self.dump
    }

    /// The number of faces.
    #[must_use]
    pub fn face_count(&self) -> usize {
        self.dump[0].unsigned_abs() as usize
    }

    /// C's `grid_find_incentre`: the centre of the largest circle in a face, and the
    /// circle's radius.
    ///
    /// # Panics
    /// If there is no such face.
    #[must_use]
    pub fn incentre(&mut self, face: usize) -> (i32, i32, f64) {
        assert!(face < self.face_count(), "no such face");
        let face = c_int::try_from(face).expect("exceeds c_int::MAX");
        let (mut x, mut y) = (0, 0);
        // SAFETY: the grid is live and has the face, and the pointers are to live integers.
        let radius =
            unsafe { oracle_grid_incentre(self.grid.as_ptr(), face, &raw mut x, &raw mut y) };
        (x, y, radius)
    }

    /// C's `grid_nearest_edge`.
    #[must_use]
    pub fn nearest_edge(&self, x: i32, y: i32) -> Option<usize> {
        // SAFETY: the grid is live, and the function only reads it.
        let edge = unsafe { oracle_grid_nearest_edge(self.grid.as_ptr(), x, y) };
        usize::try_from(edge).ok()
    }

    /// `loopgen.c`'s `generate_loop`: the colour of each face, where 0 is white, 1 is grey
    /// and 2 is black.
    ///
    /// # Panics
    /// If the grid has less than two faces, for which C aborts or never returns. It also
    /// does that if the grid has separate parts, which isn't checked.
    #[must_use]
    pub fn generate_loop(&self, rng: &mut CRandom, bias: Option<&mut Bias<'_>>) -> Vec<u8> {
        let faces = self.face_count();
        assert!(faces > 1, "C generate_loop needs two faces");
        let mut board = vec![0_u8; faces];
        let (g, rs) = (self.grid.as_ptr(), rng.as_mut_ptr());
        let colours = board.as_mut_ptr().cast::<c_char>();
        // SAFETY: the grid is live, and C only reads it. The board has a `char` for each
        // face, the rng state is live and exclusively borrowed, and the context outlives
        // the call and is what `call_bias` expects.
        unsafe {
            if let Some(bias) = bias {
                let mut ctx = BiasContext { bias, faces };
                let ctx = ptr::from_mut(&mut ctx).cast::<c_void>();
                generate_loop(g, colours, rs, Some(call_bias), ctx);
            } else {
                generate_loop(g, colours, rs, None, ptr::null_mut());
            }
        }
        board
    }
}

impl Drop for CGrid {
    fn drop(&mut self) {
        // SAFETY: the grid came from `grid_new`, whose one reference is ours.
        unsafe { grid_free(self.grid.as_ptr()) };
    }
}
