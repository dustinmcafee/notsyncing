//! Prints one generated floor per region.
//! Usage: cargo run -p notsyncing-core --example maps [seed]

use notsyncing_core::rng::Rng;
use notsyncing_core::{Pos, Region, Tile, mapgen};

fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1);
    for region in Region::ALL {
        let map = mapgen::generate(region, &mut Rng::new(seed));
        println!("== {} (depth {}) ==", region.title(), region.depth());
        for y in 0..map.h() {
            let row: String = (0..map.w())
                .map(|x| {
                    let p = Pos::new(x, y);
                    if p == map.entry {
                        return '@';
                    }
                    match map.tiles[p] {
                        Tile::Wall => '#',
                        Tile::Floor => '.',
                        Tile::Void => ' ',
                        Tile::Exit => '>',
                        Tile::Gate => 'X',
                        Tile::Plt => '^',
                    }
                })
                .collect();
            println!("{row}");
        }
    }
}
