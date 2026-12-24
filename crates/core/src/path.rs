//! Breadth-first distance fields ("Dijkstra maps") and paths derived from them.

use crate::grid::{Dir, Grid, Pos};
use std::collections::VecDeque;

pub const UNREACHABLE: u16 = u16::MAX;

/// Distance in 8-directional steps from the nearest goal to every cell that
/// can be reached through `passable` cells. Goals themselves are distance 0
/// whether or not they are passable.
pub fn flow_map(w: i32, h: i32, goals: &[Pos], passable: impl Fn(Pos) -> bool) -> Grid<u16> {
    let mut dist = Grid::new(w, h, UNREACHABLE);
    let mut queue = VecDeque::new();
    for &g in goals {
        if dist.in_bounds(g) && dist[g] == UNREACHABLE {
            dist[g] = 0;
            queue.push_back(g);
        }
    }
    while let Some(p) = queue.pop_front() {
        let next = dist[p].saturating_add(1);
        if next == UNREACHABLE {
            continue;
        }
        for d in Dir::ALL {
            let n = p.step(d);
            if dist.in_bounds(n) && dist[n] == UNREACHABLE && passable(n) {
                dist[n] = next;
                queue.push_back(n);
            }
        }
    }
    dist
}

/// The neighbour of `from` that is strictly closer to the goal, if any.
/// `usable` filters candidate cells (for example, to skip occupied ones).
pub fn downhill(flow: &Grid<u16>, from: Pos, usable: impl Fn(Pos) -> bool) -> Option<Pos> {
    let here = flow.get(from).copied().unwrap_or(UNREACHABLE);
    let mut best: Option<(u16, Pos)> = None;
    for d in Dir::ALL {
        let n = from.step(d);
        let Some(&v) = flow.get(n) else { continue };
        if v < here && best.is_none_or(|(bv, _)| v < bv) && usable(n) {
            best = Some((v, n));
        }
    }
    best.map(|(_, p)| p)
}

/// Shortest path from `from` to `to` through `passable` cells, excluding
/// `from` and including `to`. `None` if there is no route.
pub fn path(
    w: i32,
    h: i32,
    from: Pos,
    to: Pos,
    passable: impl Fn(Pos) -> bool,
) -> Option<Vec<Pos>> {
    let flow = flow_map(w, h, &[to], passable);
    if flow.get(from).copied().unwrap_or(UNREACHABLE) == UNREACHABLE {
        return None;
    }
    let mut out = Vec::new();
    let mut at = from;
    while at != to {
        at = downhill(&flow, at, |_| true)?;
        out.push(at);
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flow_counts_diagonal_steps() {
        let flow = flow_map(8, 8, &[Pos::new(0, 0)], |_| true);
        assert_eq!(flow[Pos::new(0, 0)], 0);
        assert_eq!(flow[Pos::new(3, 3)], 3);
        assert_eq!(flow[Pos::new(7, 2)], 7);
    }

    #[test]
    fn path_goes_around_a_wall() {
        // A vertical wall at x = 3 with a gap at the bottom row.
        let passable = |p: Pos| !(p.x == 3 && p.y < 5);
        let p = path(7, 6, Pos::new(1, 0), Pos::new(5, 0), passable).unwrap();
        assert_eq!(*p.last().unwrap(), Pos::new(5, 0));
        assert!(p.iter().all(|c| passable(*c)));
        assert!(p.iter().any(|c| c.y == 5), "must pass through the gap");
        // Each step is to an adjacent cell.
        let mut prev = Pos::new(1, 0);
        for c in &p {
            assert_eq!(prev.cheb(*c), 1);
            prev = *c;
        }
    }

    #[test]
    fn unreachable_target_has_no_path() {
        let passable = |p: Pos| p.x != 3;
        assert_eq!(path(7, 4, Pos::new(0, 0), Pos::new(6, 0), passable), None);
    }

    #[test]
    fn straight_moves_win_ties() {
        let p = path(9, 9, Pos::new(1, 4), Pos::new(6, 4), |_| true).unwrap();
        assert!(p.iter().all(|c| c.y == 4), "{p:?}");
    }
}
