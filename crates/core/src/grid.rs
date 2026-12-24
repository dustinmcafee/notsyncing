//! Positions, directions and a dense 2D grid.

use serde::{Deserialize, Serialize};
use std::ops::{Index, IndexMut};

#[derive(
    Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default, Serialize, Deserialize,
)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
}

impl Pos {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn step(self, dir: Dir) -> Pos {
        let (dx, dy) = dir.delta();
        Pos::new(self.x + dx, self.y + dy)
    }

    /// Chebyshev distance: the number of 8-directional steps between two cells.
    pub fn cheb(self, other: Pos) -> i32 {
        (self.x - other.x).abs().max((self.y - other.y).abs())
    }

    /// Squared Euclidean distance.
    pub fn dist2(self, other: Pos) -> i32 {
        let dx = self.x - other.x;
        let dy = self.y - other.y;
        dx * dx + dy * dy
    }

    /// The direction of the single step from `self` to an adjacent `other`.
    pub fn dir_to(self, other: Pos) -> Option<Dir> {
        Dir::from_delta(other.x - self.x, other.y - self.y)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Dir {
    N,
    E,
    S,
    W,
    NE,
    SE,
    SW,
    NW,
}

impl Dir {
    /// Orthogonal directions first, so that ties in pathfinding prefer
    /// straight moves over diagonal ones.
    pub const ALL: [Dir; 8] = [
        Dir::N,
        Dir::E,
        Dir::S,
        Dir::W,
        Dir::NE,
        Dir::SE,
        Dir::SW,
        Dir::NW,
    ];

    pub const fn delta(self) -> (i32, i32) {
        match self {
            Dir::N => (0, -1),
            Dir::E => (1, 0),
            Dir::S => (0, 1),
            Dir::W => (-1, 0),
            Dir::NE => (1, -1),
            Dir::SE => (1, 1),
            Dir::SW => (-1, 1),
            Dir::NW => (-1, -1),
        }
    }

    pub fn from_delta(dx: i32, dy: i32) -> Option<Dir> {
        Dir::ALL.into_iter().find(|d| d.delta() == (dx, dy))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Grid<T> {
    w: i32,
    h: i32,
    cells: Vec<T>,
}

impl<T: Clone> Grid<T> {
    pub fn new(w: i32, h: i32, fill: T) -> Self {
        assert!(w > 0 && h > 0, "grid dimensions must be positive");
        Grid {
            w,
            h,
            cells: vec![fill; (w * h) as usize],
        }
    }

    pub fn fill(&mut self, value: T) {
        self.cells.fill(value);
    }
}

impl<T> Grid<T> {
    pub fn w(&self) -> i32 {
        self.w
    }

    pub fn h(&self) -> i32 {
        self.h
    }

    pub fn in_bounds(&self, p: Pos) -> bool {
        p.x >= 0 && p.y >= 0 && p.x < self.w && p.y < self.h
    }

    fn idx(&self, p: Pos) -> usize {
        (p.y * self.w + p.x) as usize
    }

    pub fn get(&self, p: Pos) -> Option<&T> {
        self.in_bounds(p).then(|| &self.cells[self.idx(p)])
    }

    pub fn get_mut(&mut self, p: Pos) -> Option<&mut T> {
        if self.in_bounds(p) {
            let i = self.idx(p);
            Some(&mut self.cells[i])
        } else {
            None
        }
    }

    /// Every position in row-major order.
    pub fn positions(&self) -> impl Iterator<Item = Pos> + use<T> {
        let (w, h) = (self.w, self.h);
        (0..h).flat_map(move |y| (0..w).map(move |x| Pos::new(x, y)))
    }

    pub fn cells(&self) -> &[T] {
        &self.cells
    }
}

impl<T> Index<Pos> for Grid<T> {
    type Output = T;

    fn index(&self, p: Pos) -> &T {
        assert!(self.in_bounds(p), "grid index out of bounds: {p:?}");
        &self.cells[self.idx(p)]
    }
}

impl<T> IndexMut<Pos> for Grid<T> {
    fn index_mut(&mut self, p: Pos) -> &mut T {
        assert!(self.in_bounds(p), "grid index out of bounds: {p:?}");
        let i = self.idx(p);
        &mut self.cells[i]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dir_round_trips_through_delta() {
        for d in Dir::ALL {
            let (dx, dy) = d.delta();
            assert_eq!(Dir::from_delta(dx, dy), Some(d));
            assert_eq!(Pos::new(5, 5).dir_to(Pos::new(5, 5).step(d)), Some(d));
        }
        assert_eq!(Dir::from_delta(0, 0), None);
        assert_eq!(Dir::from_delta(2, 0), None);
    }

    #[test]
    fn grid_bounds_and_indexing() {
        let mut g = Grid::new(4, 3, 0u8);
        assert!(g.in_bounds(Pos::new(3, 2)));
        assert!(!g.in_bounds(Pos::new(4, 2)));
        assert!(!g.in_bounds(Pos::new(-1, 0)));
        g[Pos::new(3, 2)] = 9;
        assert_eq!(g.get(Pos::new(3, 2)), Some(&9));
        assert_eq!(g.get(Pos::new(9, 9)), None);
        assert_eq!(g.positions().count(), 12);
        assert_eq!(g.positions().last(), Some(Pos::new(3, 2)));
    }
}
