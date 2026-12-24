//! Floor generators, one per region.
//!
//! Every generator returns a map whose outermost ring is wall, whose
//! passable cells are all reachable from the entry, and which has exactly
//! one exit (or shut gate, on boss floors) far from the entry.

mod open;
mod rooms;
mod rows;

use crate::content::Region;
use crate::grid::{Dir, Grid, Pos};
use crate::map::{Map, Tile};
use crate::path::{self, UNREACHABLE};
use crate::rng::Rng;

pub(crate) const W: i32 = 64;
pub(crate) const H: i32 = 30;

pub fn generate(region: Region, rng: &mut Rng) -> Map {
    match region {
        Region::Heap => open::heap(rng),
        Region::Stack => rows::stack(rng),
        Region::Libs => rooms::libs(rng),
        Region::PageCache => rooms::page_cache(rng),
        Region::Gate => open::gate(rng),
        Region::Slab => rows::slab(rng),
        Region::Irq => open::irq(rng),
        Region::Ring => open::ring(rng),
    }
}

fn solid() -> Grid<Tile> {
    Grid::new(W, H, Tile::Wall)
}

fn on_border(p: Pos) -> bool {
    p.x <= 0 || p.y <= 0 || p.x >= W - 1 || p.y >= H - 1
}

/// Carves floor over an inclusive rectangle, never touching the border.
fn carve(tiles: &mut Grid<Tile>, x0: i32, y0: i32, x1: i32, y1: i32) {
    for y in y0.min(y1)..=y0.max(y1) {
        for x in x0.min(x1)..=x0.max(x1) {
            let p = Pos::new(x, y);
            if tiles.in_bounds(p) && !on_border(p) {
                tiles[p] = Tile::Floor;
            }
        }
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

/// Walls off everything outside the largest connected region and returns one
/// of its cells. `None` if the map has no floor at all.
fn keep_largest(tiles: &mut Grid<Tile>) -> Option<(Pos, usize)> {
    let region = largest_region(tiles);
    let first = *region.first()?;
    let mut keep = Grid::new(tiles.w(), tiles.h(), false);
    for &p in &region {
        keep[p] = true;
    }
    for p in tiles.positions().collect::<Vec<_>>() {
        if !keep[p] {
            tiles[p] = Tile::Wall;
        }
    }
    Some((first, region.len()))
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

/// Picks an entry and an exit that are far apart. On a boss floor the exit
/// starts as a shut gate.
fn finish(mut tiles: Grid<Tile>, any_floor: Pos, gated: bool) -> Map {
    // Two sweeps: the cell furthest from an arbitrary start is one end of a
    // long route, and the cell furthest from that is the other.
    let exit = furthest_from(&tiles, any_floor);
    let entry = furthest_from(&tiles, exit);
    tiles[exit] = if gated { Tile::Gate } else { Tile::Exit };
    Map::new(tiles, entry, exit)
}

/// A plain rectangular room. Only reached if a generator rejects every
/// attempt, which does not happen in practice but must not hang or panic.
fn fallback(gated: bool) -> Map {
    let mut tiles = solid();
    carve(&mut tiles, 1, 1, W - 2, H - 2);
    finish(tiles, Pos::new(1, 1), gated)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Invariants every generator must satisfy.
    pub(super) fn check(map: &Map, gated: bool) {
        let tiles = &map.tiles;
        assert_eq!((tiles.w(), tiles.h()), (W, H));
        assert_eq!(tiles[map.exit], if gated { Tile::Gate } else { Tile::Exit });
        assert_eq!(tiles[map.entry], Tile::Floor);
        assert_ne!(map.entry, map.exit);
        let ends = tiles
            .cells()
            .iter()
            .filter(|t| matches!(t, Tile::Exit | Tile::Gate))
            .count();
        assert_eq!(ends, 1, "exactly one way out");
        assert!(
            tiles.cells().iter().all(|t| *t != Tile::Void),
            "floors start whole"
        );

        // The border is solid, so nothing can walk or see off the map.
        for p in tiles.positions() {
            if on_border(p) {
                assert_eq!(tiles[p], Tile::Wall, "open border at {p:?}");
            }
        }

        // Every passable cell is reachable from the entry, and so is the
        // way out once it opens.
        let open = |p: Pos| tiles[p].passable() || p == map.exit;
        let flow = path::flow_map(W, H, &[map.entry], open);
        let mut floor = 0;
        for p in tiles.positions() {
            if open(p) {
                assert_ne!(flow[p], UNREACHABLE, "unreachable floor at {p:?}");
                floor += 1;
            }
        }
        assert!(
            flow[map.exit] >= 20,
            "exit only {} steps from entry",
            flow[map.exit]
        );
        assert!(floor >= 300, "only {floor} open cells");

        // Jump slots come in pairs of distinct passable cells.
        let slots = tiles.cells().iter().filter(|t| **t == Tile::Plt).count();
        assert_eq!(slots, map.links.len() * 2);
        for &(a, b) in &map.links {
            assert_eq!((tiles[a], tiles[b]), (Tile::Plt, Tile::Plt));
            assert_ne!(a, b);
            assert_eq!(map.link_of(a), Some(b));
            assert_eq!(map.link_of(b), Some(a));
        }
    }

    #[test]
    fn every_region_generates_valid_maps_for_many_seeds() {
        for region in Region::ALL {
            for seed in 0..500u64 {
                let map = generate(region, &mut Rng::new(seed));
                check(&map, region.boss().is_some());
            }
        }
    }

    #[test]
    fn generation_is_deterministic_and_varied() {
        for region in Region::ALL {
            let a = generate(region, &mut Rng::new(7));
            let b = generate(region, &mut Rng::new(7));
            assert_eq!(a, b, "{region:?}");
            // The two symmetric arenas are the same every time by design.
            if !matches!(region, Region::Gate | Region::Ring) {
                let c = generate(region, &mut Rng::new(8));
                assert_ne!(a.tiles, c.tiles, "{region:?}");
            }
        }
    }

    #[test]
    fn regions_look_different_from_each_other() {
        let maps: Vec<_> = Region::ALL
            .into_iter()
            .map(|r| generate(r, &mut Rng::new(3)).tiles)
            .collect();
        for i in 0..maps.len() {
            for j in i + 1..maps.len() {
                assert_ne!(maps[i], maps[j]);
            }
        }
    }

    #[test]
    fn only_the_libraries_have_jump_slots() {
        for region in Region::ALL {
            let with_links = (0..40u64)
                .filter(|s| !generate(region, &mut Rng::new(*s)).links.is_empty())
                .count();
            if region == Region::Libs {
                assert!(
                    with_links >= 30,
                    "only {with_links}/40 library floors have jump slots"
                );
            } else {
                assert_eq!(with_links, 0, "{region:?}");
            }
        }
    }

    #[test]
    fn fallback_rooms_are_valid() {
        check(&fallback(false), false);
        check(&fallback(true), true);
    }
}
