//! The userland heap: irregular caves, like a badly fragmented arena.

use super::{largest_region, place_entry_and_exit};
use crate::grid::{Grid, Pos};
use crate::map::{Map, Tile};
use crate::rng::Rng;

const W: i32 = 64;
const H: i32 = 30;
const WALL_PERCENT: u32 = 45;
const SMOOTHING_PASSES: usize = 5;
/// Reject caves whose main chamber covers less than this share of the map.
const MIN_OPEN_PERCENT: usize = 30;
const MAX_ATTEMPTS: usize = 64;

pub(super) fn generate(rng: &mut Rng) -> Map {
    for _ in 0..MAX_ATTEMPTS {
        let mut tiles = cave(rng);
        let region = largest_region(&tiles);
        if region.len() * 100 < (W * H) as usize * MIN_OPEN_PERCENT {
            continue;
        }
        // Wall off every pocket that is not part of the main chamber.
        let mut keep = Grid::new(W, H, false);
        for &p in &region {
            keep[p] = true;
        }
        for p in tiles.positions().collect::<Vec<_>>() {
            if !keep[p] {
                tiles[p] = Tile::Wall;
            }
        }
        return place_entry_and_exit(tiles, region[0]);
    }
    fallback()
}

fn cave(rng: &mut Rng) -> Grid<Tile> {
    let mut walls = Grid::new(W, H, true);
    for p in walls.positions().collect::<Vec<_>>() {
        let border = p.x == 0 || p.y == 0 || p.x == W - 1 || p.y == H - 1;
        walls[p] = border || rng.chance(WALL_PERCENT, 100);
    }
    for _ in 0..SMOOTHING_PASSES {
        let mut next = walls.clone();
        for p in walls.positions() {
            let border = p.x == 0 || p.y == 0 || p.x == W - 1 || p.y == H - 1;
            let mut count = 0;
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let n = Pos::new(p.x + dx, p.y + dy);
                    if walls.get(n).copied().unwrap_or(true) {
                        count += 1;
                    }
                }
            }
            next[p] = border || count >= 5;
        }
        walls = next;
    }
    let mut tiles = Grid::new(W, H, Tile::Wall);
    for p in walls.positions() {
        if !walls[p] {
            tiles[p] = Tile::Floor;
        }
    }
    tiles
}

/// A plain rectangular room. Only reached if every cave attempt was rejected,
/// which does not happen in practice but must not be able to hang or panic.
fn fallback() -> Map {
    let mut tiles = Grid::new(W, H, Tile::Wall);
    for p in tiles.positions().collect::<Vec<_>>() {
        if p.x > 0 && p.y > 0 && p.x < W - 1 && p.y < H - 1 {
            tiles[p] = Tile::Floor;
        }
    }
    place_entry_and_exit(tiles, Pos::new(1, 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fallback_room_is_valid() {
        super::super::tests::check(&fallback());
    }
}
