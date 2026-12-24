//! Regions built from long horizontal bands: the stack and the slab.

use super::{H, W, carve, fallback, finish, keep_largest, solid};
use crate::grid::Pos;
use crate::map::{Map, Tile};
use crate::rng::Rng;

/// The stack: seven frames, three rows each, joined by narrow gaps.
pub(super) fn stack(rng: &mut Rng) -> Map {
    const FRAMES: i32 = 7;
    const PITCH: i32 = 4;
    let mut tiles = solid();
    let mut spans = Vec::new();
    for i in 0..FRAMES {
        let y0 = 1 + i * PITCH;
        let x0 = rng.range(1, 9);
        let x1 = rng.range(W - 11, W - 2);
        carve(&mut tiles, x0, y0, x1, y0 + 2);
        // Locals: scattered obstacles in the middle row only, so the frame
        // stays connected along its top and bottom rows.
        for x in x0 + 1..x1 {
            if rng.chance(1, 8) {
                tiles[Pos::new(x, y0 + 1)] = Tile::Wall;
            }
        }
        spans.push((x0, x1));
    }
    // Return addresses: one or two gaps in the wall between adjacent frames,
    // within the part both frames cover.
    for i in 0..(FRAMES - 1) as usize {
        let y = 1 + i as i32 * PITCH + 3;
        let lo = spans[i].0.max(spans[i + 1].0);
        let hi = spans[i].1.min(spans[i + 1].1);
        for _ in 0..1 + rng.below(2) {
            tiles[Pos::new(rng.range(lo, hi), y)] = Tile::Floor;
        }
    }
    match keep_largest(&mut tiles) {
        Some((start, _)) => finish(tiles, start, false),
        None => fallback(false),
    }
}

/// The slab allocator: wide rows of evenly spaced objects, with openings
/// between rows.
pub(super) fn slab(rng: &mut Rng) -> Map {
    const PITCH: i32 = 5;
    let mut tiles = solid();
    let rows = (H - 2) / PITCH;
    for i in 0..rows {
        let y0 = 1 + i * PITCH;
        let y1 = (y0 + 3).min(H - 2);
        carve(&mut tiles, 1, y0, W - 2, y1);
        // Objects: a column two cells tall every sixth cell, offset per row.
        let phase = rng.range(0, 5);
        for x in 2..W - 2 {
            if (x + phase) % 6 == 0 && y1 - y0 >= 3 {
                tiles[Pos::new(x, y0 + 1)] = Tile::Wall;
                tiles[Pos::new(x, y0 + 2)] = Tile::Wall;
            }
        }
        // Openings into the next row.
        if i + 1 < rows {
            let wall_y = y0 + 4;
            for _ in 0..3 + rng.below(3) {
                let x = rng.range(2, W - 4);
                carve(&mut tiles, x, wall_y, x + 1, wall_y);
            }
        }
    }
    match keep_largest(&mut tiles) {
        Some((start, _)) => finish(tiles, start, false),
        None => fallback(false),
    }
}
