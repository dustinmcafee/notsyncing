//! What a non-player process does with its turn.

use crate::content::{Kind, LEAK_CAP};
use crate::entity::Pid;
use crate::event::Event;
use crate::game::{ACTION_COST, Game};
use crate::grid::{Dir, Grid, Pos};
use crate::path;

/// Runs one turn for `pid` and returns its cost. `flow` is the walking
/// distance to the player from every cell.
pub(crate) fn act(g: &mut Game, pid: Pid, flow: &Grid<u16>, ev: &mut Vec<Event>) -> u32 {
    let Some(me) = g.entity(pid) else {
        return ACTION_COST;
    };
    let (kind, pos, awake) = (me.kind, me.pos, me.awake);
    let player_pos = g.player_pos();
    let proto = kind.proto();

    // A leak leaks whether or not anyone is watching.
    if kind == Kind::Leak
        && let Some(e) = g.entity_mut(pid)
        && e.rss_max < LEAK_CAP
    {
        e.rss_max += 1;
        e.rss += 1;
    }

    if !awake {
        // Field of view is symmetric, so "the player sees my cell" doubles
        // as "I have line of sight to the player".
        if g.map.is_visible(pos) && pos.dist2(player_pos) <= proto.sight * proto.sight {
            if let Some(e) = g.entity_mut(pid) {
                e.awake = true;
            }
            ev.push(Event::Woke { pid, kind, pos });
        }
        return ACTION_COST;
    }

    if pos.cheb(player_pos) <= 1 {
        g.attack(pid, g.player, ev);
        return ACTION_COST;
    }

    match kind {
        Kind::Orphan if g.rng.chance(1, 4) => {
            let dir = Dir::ALL[g.rng.below(8) as usize];
            try_move(g, pid, pos, pos.step(dir), ev);
        }
        Kind::WildPointer if pos.cheb(player_pos) > 2 && g.rng.chance(1, 4) => {
            if !dereference(g, pid, pos, player_pos, ev) {
                approach(g, pid, pos, flow, ev);
            }
        }
        _ => approach(g, pid, pos, flow, ev),
    }
    ACTION_COST
}

fn try_move(g: &mut Game, pid: Pid, from: Pos, to: Pos, ev: &mut Vec<Event>) -> bool {
    if !g.map.passable(to) || g.entity_at(to).is_some() {
        return false;
    }
    if let Some(e) = g.entity_mut(pid) {
        e.pos = to;
    }
    ev.push(Event::Moved { pid, from, to });
    true
}

fn approach(g: &mut Game, pid: Pid, pos: Pos, flow: &Grid<u16>, ev: &mut Vec<Event>) {
    let next = path::downhill(flow, pos, |p| g.map.passable(p) && g.entity_at(p).is_none());
    if let Some(to) = next {
        try_move(g, pid, pos, to, ev);
    }
}

/// A wild pointer jumps to a random free cell near the player.
fn dereference(g: &mut Game, pid: Pid, from: Pos, player_pos: Pos, ev: &mut Vec<Event>) -> bool {
    for _ in 0..8 {
        let to = Pos::new(
            player_pos.x + g.rng.range(-3, 3),
            player_pos.y + g.rng.range(-3, 3),
        );
        if to == from || !g.map.passable(to) || g.entity_at(to).is_some() {
            continue;
        }
        let Some(e) = g.entity_mut(pid) else {
            return false;
        };
        e.pos = to;
        let kind = e.kind;
        let addr = g.addr(to);
        ev.push(Event::Teleported {
            pid,
            kind,
            from,
            to,
            addr,
        });
        return true;
    }
    false
}
