//! Floor generators, one per region.

mod heap;

use crate::content::Region;
use crate::grid::{Dir, Grid, Pos};
use crate::map::{Map, Tile};
use crate::path::{self, UNREACHABLE};
use crate::rng::Rng;

pub fn generate(region: Region, rng: &mut Rng) -> Map {
    match region {
        Region::Heap => heap::generate(rng),
    }
}

/// The largest 8-connected set of passable cells.
fn largest_region(tiles: &Grid<Tile>) -> Vec<Pos> {
    let mut label = Grid::new(tiles.w(), tiles.h(), false);
    let mut best: Vec<Pos> = Vec::new();
    for start in tiles.positions() {
        if label[start] || !tiles[start].passable() {
            continue;
        }
        let mut region = vec![start];
        label[start] = true;
        let mut i = 0;
        while i < region.len() {
            let p = region[i];
            i += 1;
            for d in Dir::ALL {
                let n = p.step(d);
                if tiles.get(n).is_some_and(|t| t.passable()) && !label[n] {
                    label[n] = true;
                    region.push(n);
                }
            }
        }
        if region.len() > best.len() {
            best = region;
        }
    }
    best
}

/// The passable cell furthest from `from` by walking distance. Ties go to the
/// first in row-major order.
fn furthest_from(tiles: &Grid<Tile>, from: Pos) -> Pos {
    let flow = path::flow_map(tiles.w(), tiles.h(), &[from], |p| tiles[p].passable());
    let mut best = (0u16, from);
    for p in tiles.positions() {
        let d = flow[p];
        if d != UNREACHABLE && d > best.0 {
            best = (d, p);
        }
    }
    best.1
}

/// Picks an entry and an exit that are far apart, and marks the exit tile.
fn place_entry_and_exit(mut tiles: Grid<Tile>, any_floor: Pos) -> Map {
    // Two sweeps: the cell furthest from an arbitrary start is one end of a
    // long route, and the cell furthest from that is the other.
    let exit = furthest_from(&tiles, any_floor);
    let entry = furthest_from(&tiles, exit);
    tiles[exit] = Tile::Exit;
    Map::new(tiles, entry, exit)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Invariants every generator must satisfy.
    pub(super) fn check(map: &Map) {
        let tiles = &map.tiles;
        assert_eq!(tiles[map.exit], Tile::Exit);
        assert_eq!(tiles[map.entry], Tile::Floor);
        assert_ne!(map.entry, map.exit);

        // The border is solid, so nothing can walk or see off the map.
        for p in tiles.positions() {
            if p.x == 0 || p.y == 0 || p.x == tiles.w() - 1 || p.y == tiles.h() - 1 {
                assert_eq!(tiles[p], Tile::Wall, "open border at {p:?}");
            }
        }

        // Every passable cell is reachable from the entry.
        let flow = path::flow_map(tiles.w(), tiles.h(), &[map.entry], |p| tiles[p].passable());
        for p in tiles.positions() {
            if tiles[p].passable() {
                assert_ne!(flow[p], UNREACHABLE, "unreachable floor at {p:?}");
            }
        }
        assert!(
            flow[map.exit] >= 12,
            "exit only {} steps from entry",
            flow[map.exit]
        );
        assert_eq!(
            tiles.cells().iter().filter(|t| **t == Tile::Exit).count(),
            1
        );
    }

    #[test]
    fn every_region_generates_valid_maps_for_many_seeds() {
        for region in [Region::Heap] {
            for seed in 0..1000u64 {
                let map = generate(region, &mut Rng::new(seed));
                check(&map);
            }
        }
    }

    #[test]
    fn generation_is_deterministic() {
        for seed in [0u64, 1, 0xDEAD_BEEF] {
            let a = generate(Region::Heap, &mut Rng::new(seed));
            let b = generate(Region::Heap, &mut Rng::new(seed));
            assert_eq!(a, b);
        }
        assert_ne!(
            generate(Region::Heap, &mut Rng::new(1)).tiles,
            generate(Region::Heap, &mut Rng::new(2)).tiles
        );
    }
}
