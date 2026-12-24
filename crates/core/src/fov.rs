//! Symmetric shadowcasting field of view.
//!
//! "Symmetric" means that if floor cell A can see floor cell B then B can see
//! A, which lets a monster use the player's own visibility grid to decide
//! whether it has line of sight. Slopes are exact integer fractions, so the
//! result is identical on every platform.

use crate::grid::Pos;

#[derive(Clone, Copy)]
struct Slope {
    num: i32,
    den: i32,
}

#[derive(Clone, Copy)]
struct Row {
    depth: i32,
    start: Slope,
    end: Slope,
}

impl Row {
    /// `depth * start`, rounding ties up.
    fn min_col(&self) -> i32 {
        (2 * self.depth * self.start.num + self.start.den).div_euclid(2 * self.start.den)
    }

    /// `depth * end`, rounding ties down.
    fn max_col(&self) -> i32 {
        -((self.end.den - 2 * self.depth * self.end.num).div_euclid(2 * self.end.den))
    }

    fn is_symmetric(&self, col: i32) -> bool {
        col * self.start.den >= self.depth * self.start.num
            && col * self.end.den <= self.depth * self.end.num
    }

    fn next(&self) -> Row {
        Row {
            depth: self.depth + 1,
            ..*self
        }
    }
}

fn slope(depth: i32, col: i32) -> Slope {
    Slope {
        num: 2 * col - 1,
        den: 2 * depth,
    }
}

/// Calls `mark` for every cell visible from `origin` within `radius`.
///
/// `opaque` must return `true` for cells that block sight, including cells
/// outside the map. `mark` may be called with out-of-bounds positions (the
/// outer face of a boundary wall) and may be called more than once per cell.
pub fn compute(origin: Pos, radius: i32, opaque: impl Fn(Pos) -> bool, mut mark: impl FnMut(Pos)) {
    mark(origin);
    // A slightly generous disc: r^2 + r gives a rounder shape than r^2.
    let limit = radius * radius + radius;
    let mut stack: Vec<Row> = Vec::new();

    for quadrant in 0..4 {
        let transform = |depth: i32, col: i32| match quadrant {
            0 => Pos::new(origin.x + col, origin.y - depth),
            1 => Pos::new(origin.x + col, origin.y + depth),
            2 => Pos::new(origin.x + depth, origin.y + col),
            _ => Pos::new(origin.x - depth, origin.y + col),
        };

        stack.clear();
        stack.push(Row {
            depth: 1,
            start: Slope { num: -1, den: 1 },
            end: Slope { num: 1, den: 1 },
        });

        while let Some(mut row) = stack.pop() {
            if row.depth > radius {
                continue;
            }
            let mut prev_wall: Option<bool> = None;
            for col in row.min_col()..=row.max_col() {
                let p = transform(row.depth, col);
                let wall = opaque(p);
                if (wall || row.is_symmetric(col)) && origin.dist2(p) <= limit {
                    mark(p);
                }
                if prev_wall == Some(true) && !wall {
                    row.start = slope(row.depth, col);
                }
                if prev_wall == Some(false) && wall {
                    let mut next = row.next();
                    next.end = slope(row.depth, col);
                    stack.push(next);
                }
                prev_wall = Some(wall);
            }
            if prev_wall == Some(false) {
                stack.push(row.next());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::Grid;
    use crate::rng::Rng;

    fn visible_from(walls: &Grid<bool>, origin: Pos, radius: i32) -> Grid<bool> {
        let mut vis = Grid::new(walls.w(), walls.h(), false);
        compute(
            origin,
            radius,
            |p| walls.get(p).copied().unwrap_or(true),
            |p| {
                if let Some(v) = vis.get_mut(p) {
                    *v = true;
                }
            },
        );
        vis
    }

    #[test]
    fn open_room_is_fully_visible() {
        let mut walls = Grid::new(11, 11, false);
        for p in walls.positions().collect::<Vec<_>>() {
            if p.x == 0 || p.y == 0 || p.x == 10 || p.y == 10 {
                walls[p] = true;
            }
        }
        let vis = visible_from(&walls, Pos::new(5, 5), 20);
        assert!(vis.cells().iter().all(|v| *v));
    }

    #[test]
    fn wall_blocks_what_is_behind_it() {
        let mut walls = Grid::new(11, 5, false);
        for y in 0..5 {
            walls[Pos::new(5, y)] = true;
        }
        let vis = visible_from(&walls, Pos::new(2, 2), 20);
        assert!(vis[Pos::new(5, 2)], "the wall itself is seen");
        assert!(vis[Pos::new(4, 2)]);
        for y in 0..5 {
            for x in 6..11 {
                assert!(!vis[Pos::new(x, y)], "({x},{y}) should be hidden");
            }
        }
    }

    #[test]
    fn radius_limits_sight() {
        let walls = Grid::new(41, 41, false);
        let origin = Pos::new(20, 20);
        let vis = visible_from(&walls, origin, 5);
        assert!(vis[Pos::new(25, 20)]);
        assert!(!vis[Pos::new(26, 20)]);
        assert!(!vis[Pos::new(25, 25)]);
    }

    #[test]
    fn floor_to_floor_visibility_is_symmetric() {
        let mut rng = Rng::new(0xF00D);
        for _ in 0..40 {
            let mut walls = Grid::new(24, 16, false);
            for p in walls.positions().collect::<Vec<_>>() {
                walls[p] = rng.chance(30, 100);
            }
            let floors: Vec<Pos> = walls.positions().filter(|p| !walls[*p]).collect();
            for _ in 0..12 {
                let a = *rng.pick(&floors).unwrap();
                let from_a = visible_from(&walls, a, 9);
                for b in &floors {
                    if from_a[*b] {
                        let from_b = visible_from(&walls, *b, 9);
                        assert!(from_b[a], "{a:?} sees {b:?} but not the reverse");
                    }
                }
            }
        }
    }
}
