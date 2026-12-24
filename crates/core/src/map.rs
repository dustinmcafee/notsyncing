//! A single floor: its tiles and what the player knows about them.

use crate::grid::{Grid, Pos};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug, Serialize, Deserialize)]
pub enum Tile {
    /// Unmapped address space. Blocks movement and sight.
    Wall,
    /// A mapped page.
    Floor,
    /// A page that has been reclaimed. Blocks movement but not sight.
    Void,
    /// The way down to the next region.
    Exit,
}

impl Tile {
    pub fn passable(self) -> bool {
        matches!(self, Tile::Floor | Tile::Exit)
    }

    pub fn opaque(self) -> bool {
        matches!(self, Tile::Wall)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Map {
    pub tiles: Grid<Tile>,
    /// Cells the player has ever seen.
    pub seen: Grid<bool>,
    /// Cells in the player's field of view right now.
    pub visible: Grid<bool>,
    /// The tick at which each cell was last in view. Drives LRU reclaim.
    pub last_used: Grid<u32>,
    pub entry: Pos,
    pub exit: Pos,
}

impl Map {
    pub fn new(tiles: Grid<Tile>, entry: Pos, exit: Pos) -> Self {
        let (w, h) = (tiles.w(), tiles.h());
        Map {
            tiles,
            seen: Grid::new(w, h, false),
            visible: Grid::new(w, h, false),
            last_used: Grid::new(w, h, 0),
            entry,
            exit,
        }
    }

    pub fn w(&self) -> i32 {
        self.tiles.w()
    }

    pub fn h(&self) -> i32 {
        self.tiles.h()
    }

    pub fn in_bounds(&self, p: Pos) -> bool {
        self.tiles.in_bounds(p)
    }

    /// Out-of-bounds cells are impassable.
    pub fn passable(&self, p: Pos) -> bool {
        self.tiles.get(p).is_some_and(|t| t.passable())
    }

    /// Out-of-bounds cells are opaque.
    pub fn opaque(&self, p: Pos) -> bool {
        self.tiles.get(p).is_none_or(|t| t.opaque())
    }

    pub fn is_visible(&self, p: Pos) -> bool {
        self.visible.get(p).copied().unwrap_or(false)
    }

    pub fn is_seen(&self, p: Pos) -> bool {
        self.seen.get(p).copied().unwrap_or(false)
    }
}
