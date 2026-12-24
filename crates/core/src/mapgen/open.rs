//! Regions that are one irregular open space: caves, fields and arenas.

use super::{H, W, fallback, finish, keep_largest, on_border, solid};
use crate::grid::{Grid, Pos};
use crate::map::{Map, Tile};
use crate::rng::Rng;

const MAX_ATTEMPTS: usize = 64;

/// The userland heap: irregular caves, like a badly fragmented arena.
pub(super) fn heap(rng: &mut Rng) -> Map {
    const WALL_PERCENT: u32 = 45;
    const SMOOTHING_PASSES: usize = 5;
    for _ in 0..MAX_ATTEMPTS {
        let mut walls = Grid::new(W, H, true);
        for p in walls.positions().collect::<Vec<_>>() {
            walls[p] = on_border(p) || rng.chance(WALL_PERCENT, 100);
        }
        for _ in 0..SMOOTHING_PASSES {
            let mut next = walls.clone();
            for p in walls.positions() {
                let mut count = 0;
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let n = Pos::new(p.x + dx, p.y + dy);
                        count += i32::from(walls.get(n).copied().unwrap_or(true));
                    }
                }
                next[p] = on_border(p) || count >= 5;
            }
            walls = next;
        }
        let mut tiles = solid();
        for p in walls.positions() {
            if !walls[p] {
                tiles[p] = Tile::Floor;
            }
        }
        if let Some((start, size)) = keep_largest(&mut tiles)
            && size * 100 >= (W * H) as usize * 30
        {
            return finish(tiles, start, false);
        }
    }
    fallback(false)
}

/// Interrupt context: open ground with scattered single obstacles.
pub(super) fn irq(rng: &mut Rng) -> Map {
    for _ in 0..MAX_ATTEMPTS {
        let mut tiles = solid();
        for p in tiles.positions().collect::<Vec<_>>() {
            if !on_border(p) && !rng.chance(9, 100) {
                tiles[p] = Tile::Floor;
            }
        }
        if let Some((start, size)) = keep_largest(&mut tiles)
            && size >= 1000
        {
            return finish(tiles, start, false);
        }
    }
    fallback(false)
}

/// True inside the ellipse centred on the map with the given radii, in
/// half-cell units so that the centre can sit between cells.
fn in_ellipse(p: Pos, rx2: i64, ry2: i64) -> bool {
    let dx = i64::from(2 * p.x - (W - 1));
    let dy = i64::from(2 * p.y - (H - 1));
    dx * dx * ry2 * ry2 + dy * dy * rx2 * rx2 <= rx2 * rx2 * ry2 * ry2
}

/// The syscall gate: one oval hall with pillars for cover.
pub(super) fn gate(_rng: &mut Rng) -> Map {
    let mut tiles = solid();
    for p in tiles.positions().collect::<Vec<_>>() {
        if !on_border(p) && in_ellipse(p, 58, 25) {
            tiles[p] = Tile::Floor;
        }
    }
    // Pillars, mirrored in both axes so the hall is symmetric.
    for (dx, dy) in [(9, 4), (19, 0), (14, 8), (4, 9)] {
        for (sx, sy) in [(1, 1), (-1, 1), (1, -1), (-1, -1)] {
            for (ox, oy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let p = Pos::new(W / 2 + sx * dx + ox - 1, H / 2 + sy * dy + oy - 1);
                if tiles.in_bounds(p) {
                    tiles[p] = Tile::Wall;
                }
            }
        }
    }
    match keep_largest(&mut tiles) {
        Some((start, _)) => finish(tiles, start, true),
        None => fallback(true),
    }
}

/// The NIC ring buffer: a ring of floor around a solid core.
pub(super) fn ring(_rng: &mut Rng) -> Map {
    let mut tiles = solid();
    for p in tiles.positions().collect::<Vec<_>>() {
        if !on_border(p) && in_ellipse(p, 60, 27) && !in_ellipse(p, 36, 13) {
            tiles[p] = Tile::Floor;
        }
    }
    match keep_largest(&mut tiles) {
        Some((start, _)) => finish(tiles, start, true),
        None => fallback(true),
    }
}
