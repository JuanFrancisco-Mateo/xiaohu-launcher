//! The area in which near things are drawn whole keeps still while the camera does (with `XIAOHU_NATIVE_CULL_AREA=1`; not by itself, for it may cost
//! frames: 29 Dec 2026).
//! (Classic has the same, asked for as `nearby`.)
//!
//! Once a frame the title makes that area from the corners of its view (`+0xA1C600`): each corner's point at
//! the near end of the view and at the far one, by the inverse of the camera's, the projection's and the
//! picture's matrix together (`+0x55CA220`). The far end is about 10,000 m away and the near one 5 cm, and with
//! 32 bits a number the inverse has no digits left for the far one: with the camera still, each far corner is
//! some 200 m elsewhere from one frame to the next. Small things at the edge of the area, flowers beside the
//! player, are left out for single frames.
//!
//! The far corners are worked out once more here, from the same three matrices and with 64 bits, and written
//! over the title's. Eight calls a frame at most, well under a microsecond each.

use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

use xiaohu_native_loader::DetourError;

use super::{Mend, Site};

pub(super) const MEND: Mend = Mend {
    switch: "XIAOHU_NATIVE_CULL_AREA",
    by_itself: false,
    does: "near things are chosen by a view whose far corners keep still",
    sites: &SITES,
    place,
};

/// `fn(view, x, y, near point, far point)`: where a place of the picture lies in the world, at both ends.
type Corner = unsafe extern "system" fn(*const u8, f32, f32, *mut [f32; 4], *mut [f32; 4]);
const CORNER: usize = 0x55C_A220;

/// The calls of it as the area is made: four for one of five points, four for one of eight.
const CALLS: [(usize, [u8; 5]); 8] = [
    (0xA1_C6C9, [0xE8, 0x52, 0xDB, 0xBA, 0x04]),
    (0xA1_C6E6, [0xE8, 0x35, 0xDB, 0xBA, 0x04]),
    (0xA1_C703, [0xE8, 0x18, 0xDB, 0xBA, 0x04]),
    (0xA1_C720, [0xE8, 0xFB, 0xDA, 0xBA, 0x04]),
    (0xA1_C8AB, [0xE8, 0x70, 0xD9, 0xBA, 0x04]),
    (0xA1_C8CD, [0xE8, 0x4E, 0xD9, 0xBA, 0x04]),
    (0xA1_C8EF, [0xE8, 0x2C, 0xD9, 0xBA, 0x04]),
    (0xA1_C914, [0xE8, 0x07, 0xD9, 0xBA, 0x04]),
];

/// Where a view has the camera's matrix, the projection's and the picture's: four rows of four numbers.
const MATRICES: [usize; 3] = [0x40, 0x80, 0x200];

#[rustfmt::skip]
static SITES: [Site; 12] = [
    // The function's beginning, and where it reads each matrix.
    (CORNER, &[0x48, 0x81, 0xEC, 0x88, 0x00, 0x00, 0x00]),
    (0x55C_A256, &[
        0xC5, 0xF8, 0x28, 0xA9, 0x90, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0x79, 0x18, 0x41, 0x44,
        0xC5, 0x78, 0x28, 0x81, 0xB0, 0x00, 0x00, 0x00, 0xC4, 0x62, 0x79, 0x18, 0x49, 0x4C,
        0xC5, 0xF8, 0x28, 0xB1, 0x80, 0x00, 0x00, 0x00, 0xC4, 0xE2, 0x79, 0x18, 0x59, 0x40,
        0xC5, 0xF8, 0x28, 0xB9, 0xA0, 0x00, 0x00, 0x00,
    ]),
    (0x55C_A334, &[0xC5, 0x78, 0x28, 0x81, 0x00, 0x02, 0x00, 0x00]),
    (0x55C_A35B, &[0xC5, 0xF8, 0x28, 0xB9, 0x30, 0x02, 0x00, 0x00]),
    (CALLS[0].0, &CALLS[0].1), (CALLS[1].0, &CALLS[1].1), (CALLS[2].0, &CALLS[2].1), (CALLS[3].0, &CALLS[3].1),
    (CALLS[4].0, &CALLS[4].1), (CALLS[5].0, &CALLS[5].1), (CALLS[6].0, &CALLS[6].1), (CALLS[7].0, &CALLS[7].1),
];

static BASE: AtomicUsize = AtomicUsize::new(0);

unsafe extern "system" fn corner(view: *const u8, x: f32, y: f32, near: *mut [f32; 4], far: *mut [f32; 4]) {
    // SAFETY: the function this stands in for, with its arguments; then the matrices it has just read and the
    // point it has just written.
    unsafe {
        std::mem::transmute::<usize, Corner>(BASE.load(Relaxed) + CORNER)(view, x, y, near, far);
        let matrices = MATRICES.map(|at| view.add(at).cast::<[[f32; 4]; 4]>().read_unaligned());
        if let Some(point) = far_point(&matrices, x, y) {
            far.write_unaligned(point);
        }
    }
}

type Matrix = [[f64; 4]; 4];

fn product(a: &Matrix, b: &Matrix) -> Matrix {
    a.map(|row| std::array::from_fn(|c| (0..4).map(|k| row[k] * b[k][c]).sum()))
}

/// The row `h` with `h * m = to`, by elimination with the largest pivot. None when there is no such row.
fn solve(m: &Matrix, to: [f64; 4]) -> Option<[f64; 4]> {
    // One equation for each column of `m`.
    let mut rows: [[f64; 5]; 4] =
        std::array::from_fn(|c| std::array::from_fn(|k| if k < 4 { m[k][c] } else { to[c] }));
    for col in 0..4 {
        let pivot = (col..4).max_by(|&a, &b| rows[a][col].abs().total_cmp(&rows[b][col].abs()))?;
        rows.swap(col, pivot);
        let top = rows[col];
        if top[col] == 0.0 || !top[col].is_finite() {
            return None;
        }
        for (_, row) in rows.iter_mut().enumerate().filter(|&(r, _)| r != col) {
            let times = row[col] / top[col];
            for (value, above) in row.iter_mut().zip(top) {
                *value -= times * above;
            }
        }
    }
    Some(std::array::from_fn(|k| rows[k][4] / rows[k][k]))
}

/// The point of the world that `[camera, projection, picture]` put at `(x, y)` of the picture and at its far
/// end, as the title gives it: the fourth number is 1. None: there is none, and the title's own stands.
fn far_point(matrices: &[[[f32; 4]; 4]; 3], x: f32, y: f32) -> Option<[f32; 4]> {
    let [camera, projection, picture] = matrices.map(|m| m.map(|row| row.map(f64::from)));
    let onto_picture = product(&product(&camera, &projection), &picture);
    let [a, b, c, w] = solve(&onto_picture, [f64::from(x), f64::from(y), 1.0, 1.0])?;
    let point = [a / w, b / w, c / w].map(|v| v as f32);
    point.iter().all(|v| v.is_finite()).then_some([point[0], point[1], point[2], 1.0])
}

/// # Safety
/// [`Mend::place`].
unsafe fn place(base: usize) -> Result<(), DetourError> {
    BASE.store(base, Relaxed);
    for (n, (at, call)) in CALLS.iter().enumerate() {
        // SAFETY: a direct call, just compared, of a function with the signature of ours.
        if let Err(e) = unsafe { xiaohu_native_loader::call_site(base + at, call, corner as *const () as usize) } {
            // (Each call is right by itself: those that are in stay.)
            tracing::warn!("the engine: only {n} of {} far corners are worked out anew", CALLS.len());
            return Err(e);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A camera at `c`, turned a quarter round, with the title's projection and the 416 x 240 picture it makes
    /// the area for. The upscaler moves the picture by `jitter`, parts of a pixel.
    fn view(c: [f32; 3], jitter: [f32; 2]) -> [[[f32; 4]; 4]; 3] {
        [
            [[0.0, 1.0, 0.0, 0.0], [-1.0, 0.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [c[1], -c[0], -c[2], 1.0]],
            [
                [1.218_750_1, 0.0, 0.0, 0.0],
                [0.0, 2.166_667, 0.0, 0.0],
                [2.0 * jitter[0] / 2560.0, 2.0 * jitter[1] / 1440.0, -1.000_005, -1.0],
                [0.0, 0.0, -0.050_000_25, 0.0],
            ],
            [[208.0, 0.0, 0.0, 0.0], [0.0, -120.0, 0.0, 0.0], [0.0, 0.0, 1.0, 0.0], [208.0, 120.0, 0.0, 1.0]],
        ]
    }

    const PLACE: [f32; 3] = [-3805.496, -6096.4756, 2592.5566];
    const CORNERS: [(f32, f32, f64, f64); 4] =
        [(0.0, 0.0, -1.0, 1.0), (416.0, 0.0, 1.0, 1.0), (416.0, 240.0, 1.0, -1.0), (0.0, 240.0, -1.0, -1.0)];

    #[test]
    fn a_far_corner_lies_at_the_far_end_of_the_view() {
        let matrices = view(PLACE, [0.0; 2]);
        let p = matrices[1].map(|row| row.map(f64::from));
        // Depth 1 is where z * p22 + p32 is z * p23.
        let z = p[3][2] / (p[2][3] - p[2][2]);
        for (x, y, right, up) in CORNERS {
            let seen = [right * -z / p[0][0], up * -z / p[1][1], z];
            let [cx, cy, cz] = PLACE.map(f64::from);
            let want = [cx + seen[1], cy - seen[0], cz + seen[2]];
            let got = far_point(&matrices, x, y).unwrap();
            assert!((0..3).all(|k| (f64::from(got[k]) - want[k]).abs() < 0.01), "({x}, {y}): {got:?}, not {want:?}");
            assert_eq!(got[3], 1.0);
        }
    }

    #[test]
    fn it_moves_by_the_pictures_trembling_alone() {
        for (x, y, ..) in CORNERS {
            let [a, b] = [[0.5, 0.5], [-0.5, -0.5]].map(|jitter| far_point(&view(PLACE, jitter), x, y).unwrap());
            let moved = (0..3).map(|k| (f64::from(a[k]) - f64::from(b[k])).powi(2)).sum::<f64>().sqrt();
            assert!(moved < 40.0, "({x}, {y}) moved by {moved}");
        }
    }

    #[test]
    fn a_view_without_a_way_back_keeps_the_titles_point() {
        let mut matrices = view(PLACE, [0.0; 2]);
        matrices[1][0][0] = 0.0;
        assert_eq!(far_point(&matrices, 0.0, 0.0), None);
        matrices[1][0][0] = f32::NAN;
        assert_eq!(far_point(&matrices, 0.0, 0.0), None);
    }

    #[test]
    fn every_call_is_one_of_the_function() {
        for (at, call) in CALLS {
            let to = i32::from_le_bytes(call[1..].try_into().unwrap()) as isize;
            assert_eq!((call[0], (at + 5).wrapping_add_signed(to)), (0xE8, CORNER), "+{at:#x}");
        }
    }
}
