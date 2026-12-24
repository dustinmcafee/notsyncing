//! Regions built from rooms: the shared libraries and the page cache.

use super::{H, W, carve, fallback, finish, keep_largest, solid};
use crate::grid::Pos;
use crate::map::{Map, Tile};
use crate::rng::Rng;

#[derive(Clone, Copy)]
struct Rect {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Rect {
    fn centre(self) -> Pos {
        Pos::new(self.x + self.w / 2, self.y + self.h / 2)
    }
}

/// Recursively splits `area` into leaves no larger than a room should be.
/// Leaves come out in an order where consecutive ones are near each other.
fn split(area: Rect, rng: &mut Rng, leaves: &mut Vec<Rect>) {
    const MAX_W: i32 = 18;
    const MAX_H: i32 = 11;
    const MIN_W: i32 = 8;
    const MIN_H: i32 = 6;
    // Anything over the maximum is big enough to cut into two legal halves.
    const _: () = assert!(MAX_W + 1 >= 2 * MIN_W && MAX_H + 1 >= 2 * MIN_H);
    let wide = area.w > MAX_W;
    let tall = area.h > MAX_H;
    if wide && (!tall || area.w * H >= area.h * W) {
        let cut = rng.range(MIN_W, area.w - MIN_W);
        split(Rect { w: cut, ..area }, rng, leaves);
        split(
            Rect {
                x: area.x + cut,
                w: area.w - cut,
                ..area
            },
            rng,
            leaves,
        );
    } else if tall {
        let cut = rng.range(MIN_H, area.h - MIN_H);
        split(Rect { h: cut, ..area }, rng, leaves);
        split(
            Rect {
                y: area.y + cut,
                h: area.h - cut,
                ..area
            },
            rng,
            leaves,
        );
    } else {
        leaves.push(area);
    }
}

/// An L-shaped corridor between two cells.
fn corridor(tiles: &mut crate::grid::Grid<Tile>, a: Pos, b: Pos, horizontal_first: bool) {
    if horizontal_first {
        carve(tiles, a.x, a.y, b.x, a.y);
        carve(tiles, b.x, a.y, b.x, b.y);
    } else {
        carve(tiles, a.x, a.y, a.x, b.y);
        carve(tiles, a.x, b.y, b.x, b.y);
    }
}

/// Shared libraries: rooms joined by corridors, with two pairs of jump slots.
pub(super) fn libs(rng: &mut Rng) -> Map {
    let mut leaves = Vec::new();
    split(
        Rect {
            x: 1,
            y: 1,
            w: W - 2,
            h: H - 2,
        },
        rng,
        &mut leaves,
    );

    let mut tiles = solid();
    let mut rooms: Vec<Rect> = Vec::new();
    for leaf in &leaves {
        let w = rng.range(5, (leaf.w - 2).max(5)).min(leaf.w - 1);
        let h = rng.range(3, (leaf.h - 2).max(3)).min(leaf.h - 1);
        let x = leaf.x + rng.range(0, (leaf.w - w - 1).max(0));
        let y = leaf.y + rng.range(0, (leaf.h - h - 1).max(0));
        carve(&mut tiles, x, y, x + w - 1, y + h - 1);
        rooms.push(Rect { x, y, w, h });
    }
    // A chain through every room guarantees one connected floor; a few
    // extra links make loops so there is more than one way round.
    for pair in rooms.windows(2) {
        let flip = rng.chance(1, 2);
        corridor(&mut tiles, pair[0].centre(), pair[1].centre(), flip);
    }
    for _ in 0..2 {
        let a = rooms[rng.below(rooms.len() as u32) as usize];
        let b = rooms[rng.below(rooms.len() as u32) as usize];
        let flip = rng.chance(1, 2);
        corridor(&mut tiles, a.centre(), b.centre(), flip);
    }

    let Some((start, _)) = keep_largest(&mut tiles) else {
        return fallback(false);
    };
    let mut map = finish(tiles, start, false);

    // Jump slots: bind the centres of rooms a long way apart in the chain.
    let n = rooms.len();
    if n >= 4 {
        for (i, j) in [(0, n / 2), (n / 4, 3 * n / 4)] {
            let (a, b) = (rooms[i].centre(), rooms[j].centre());
            let free = |p: Pos| map.tiles[p] == Tile::Floor && p != map.entry;
            let unused = map.link_of(a).is_none() && map.link_of(b).is_none();
            if a != b && free(a) && free(b) && unused {
                map.tiles[a] = Tile::Plt;
                map.tiles[b] = Tile::Plt;
                map.links.push((a, b));
            }
        }
    }
    map
}

/// The page cache: a regular grid of identical rooms with doors between.
pub(super) fn page_cache(rng: &mut Rng) -> Map {
    const COLS: i32 = 7;
    const ROWS: i32 = 4;
    const ROOM_W: i32 = 8;
    const ROOM_H: i32 = 6;
    let room = |c: i32, r: i32| (1 + c * (ROOM_W + 1), 1 + r * (ROOM_H + 1));

    let mut tiles = solid();
    for r in 0..ROWS {
        for c in 0..COLS {
            let (x, y) = room(c, r);
            carve(&mut tiles, x, y, x + ROOM_W - 1, y + ROOM_H - 1);
        }
    }

    // Opens a door in the wall between a room and its right or lower
    // neighbour.
    let door = |tiles: &mut crate::grid::Grid<Tile>, c: i32, r: i32, right: bool, rng: &mut Rng| {
        let (x, y) = room(c, r);
        let p = if right {
            Pos::new(x + ROOM_W, y + rng.range(0, ROOM_H - 1))
        } else {
            Pos::new(x + rng.range(0, ROOM_W - 1), y + ROOM_H)
        };
        tiles[p] = Tile::Floor;
    };

    // A random spanning tree over the grid of rooms, so every room can be
    // reached, then extra doors on about a third of the remaining walls.
    let index = |c: i32, r: i32| (r * COLS + c) as usize;
    let mut joined = vec![false; (COLS * ROWS) as usize];
    let mut stack = vec![(rng.range(0, COLS - 1), rng.range(0, ROWS - 1))];
    joined[index(stack[0].0, stack[0].1)] = true;
    let mut opened: Vec<(i32, i32, bool)> = Vec::new();
    while let Some(&(c, r)) = stack.last() {
        let mut next: Vec<(i32, i32)> = [(c + 1, r), (c - 1, r), (c, r + 1), (c, r - 1)]
            .into_iter()
            .filter(|&(nc, nr)| (0..COLS).contains(&nc) && (0..ROWS).contains(&nr))
            .filter(|&(nc, nr)| !joined[index(nc, nr)])
            .collect();
        if next.is_empty() {
            stack.pop();
            continue;
        }
        rng.shuffle(&mut next);
        let (nc, nr) = next[0];
        let (dc, dr, right) = (c.min(nc), r.min(nr), nr == r);
        door(&mut tiles, dc, dr, right, rng);
        opened.push((dc, dr, right));
        joined[index(nc, nr)] = true;
        stack.push((nc, nr));
    }
    for r in 0..ROWS {
        for c in 0..COLS {
            for right in [true, false] {
                let exists = if right { c + 1 < COLS } else { r + 1 < ROWS };
                if exists && !opened.contains(&(c, r, right)) && rng.chance(1, 3) {
                    door(&mut tiles, c, r, right, rng);
                }
            }
        }
    }

    match keep_largest(&mut tiles) {
        Some((start, _)) => finish(tiles, start, false),
        None => fallback(false),
    }
}
