//! Syscalls and file descriptors: what the kernel checks, and what it does.

use super::combat::Removal;
use super::{ACTION_COST, Game};
use crate::content::{self, Errno, FdItem, Kind, Perk, Syscall};
use crate::entity::Entity;
use crate::event::Event;
use crate::grid::Pos;
use crate::map::Tile;

impl Game {
    /// CPU quantum a call would cost right now.
    pub fn cost_of(&self, sys: Syscall, target: Option<Pos>) -> i32 {
        let through_wall = sys == Syscall::Mmap
            && target.is_some_and(|p| self.map.tiles.get(p) == Some(&Tile::Wall));
        let base = if through_wall {
            content::MMAP_WALL_COST
        } else {
            sys.cost()
        };
        if self.has_perk(Perk::Libseccomp) && base > 1 {
            base - 1
        } else {
            base
        }
    }

    /// A process at `pos` that the player can see and that is within `range`.
    fn seen_process(&self, target: Option<Pos>, range: i32) -> Result<&Entity, Errno> {
        let pos = target.ok_or(Errno::Einval)?;
        let e = self.entity_at(pos).ok_or(Errno::Esrch)?;
        if e.is_kernel() {
            return Err(Errno::Eperm);
        }
        if e.is_player() {
            return Err(Errno::Einval);
        }
        if !self.map.is_visible(pos) || self.player_pos().cheb(pos) > range {
            return Err(Errno::Esrch);
        }
        Ok(e)
    }

    /// Floor cells `mlock` would newly pin.
    pub fn mlock_cells(&self) -> Vec<Pos> {
        let me = self.player_pos();
        let r = content::MLOCK_RADIUS;
        (-r..=r)
            .flat_map(|dy| (-r..=r).map(move |dx| Pos::new(me.x + dx, me.y + dy)))
            .filter(|p| self.map.tiles.get(*p) == Some(&Tile::Floor) && !self.map.locked[*p])
            .collect()
    }

    /// Whether the player could make this syscall right now, and what it
    /// would cost in CPU quantum.
    pub fn check(&self, sys: Syscall, target: Option<Pos>) -> Result<i32, Errno> {
        if !self.knows(sys) {
            return Err(Errno::Enosys);
        }
        let me = self.player();
        match sys {
            Syscall::Fork => {
                if !self.class.can_fork() {
                    return Err(Errno::Eperm);
                }
                let held = self.children().count() + self.dead_children.len();
                if held >= self.max_children() || self.entities.len() >= content::PROCESS_LIMIT {
                    return Err(Errno::Eagain);
                }
                if self.class != content::Class::Rust && me.rss < content::FORK_MIN_RSS {
                    return Err(Errno::Enomem);
                }
                if self.free_neighbour(me.pos).is_none() {
                    return Err(Errno::Enospc);
                }
            }
            Syscall::Kill => {
                self.seen_process(target, sys.range())?;
            }
            Syscall::Mmap => {
                let pos = target.ok_or(Errno::Einval)?;
                let reachable = self.map.interior(pos)
                    && me.pos.cheb(pos) <= sys.range()
                    && self.entity_at(pos).is_none();
                let mappable = matches!(self.map.tiles.get(pos), Some(Tile::Void | Tile::Wall));
                if !reachable || !mappable {
                    return Err(Errno::Einval);
                }
            }
            Syscall::Madvise => {
                if me.rss < content::MADVISE_MIN_RSS {
                    return Err(Errno::Enomem);
                }
            }
            Syscall::Nice => {}
            Syscall::Exec => {
                if self.execed {
                    return Err(Errno::Etxtbsy);
                }
            }
            Syscall::Mlock => {
                if self.mlock_cells().is_empty() {
                    return Err(Errno::Einval);
                }
            }
            Syscall::Pipe => {
                let pos = target.ok_or(Errno::Einval)?;
                let ok = pos != me.pos
                    && me.pos.cheb(pos) <= sys.range()
                    && self.map.is_visible(pos)
                    && self.map.passable(pos)
                    && self.entity_at(pos).is_none();
                if !ok {
                    return Err(Errno::Einval);
                }
            }
            Syscall::Sigaction => {
                if self.handlers >= content::HANDLERS_MAX {
                    return Err(Errno::Einval);
                }
            }
            Syscall::Ptrace => {
                let e = self.seen_process(target, sys.range())?;
                if e.kind.is_boss() || e.kind.invulnerable() {
                    return Err(Errno::Eperm);
                }
                if !e.is_hostile() {
                    return Err(Errno::Einval);
                }
            }
            Syscall::Dup2 => {
                self.seen_process(target, sys.range())?;
            }
            Syscall::Wait => {
                if self.dead_children.is_empty() {
                    return Err(Errno::Echild);
                }
            }
        }
        let cost = self.cost_of(sys, target);
        if self.cpu < cost {
            return Err(Errno::Eagain);
        }
        Ok(cost)
    }

    /// Cells that are a sensible target for `sys`, nearest first. A cell
    /// still counts if the only obstacle is not having the CPU for it.
    pub fn targets(&self, sys: Syscall) -> Vec<Pos> {
        if !sys.targeted() {
            return Vec::new();
        }
        self.cells_within(
            sys.range(),
            |p| !matches!(self.check(sys, Some(p)), Err(e) if e != Errno::Eagain),
        )
    }

    fn cells_within(&self, r: i32, ok: impl Fn(Pos) -> bool) -> Vec<Pos> {
        let me = self.player_pos();
        let mut cells: Vec<Pos> = (-r..=r)
            .flat_map(|dy| (-r..=r).map(move |dx| Pos::new(me.x + dx, me.y + dy)))
            .filter(|p| self.map.in_bounds(*p) && ok(*p))
            .collect();
        cells.sort_by_key(|p| (me.dist2(*p), p.y, p.x));
        cells
    }

    pub(super) fn syscall(
        &mut self,
        sys: Syscall,
        target: Option<Pos>,
        ev: &mut Vec<Event>,
    ) -> Option<u32> {
        let cost = match self.check(sys, target) {
            Ok(cost) => cost,
            Err(errno) => {
                ev.push(Event::Errno {
                    call: sys.name(),
                    errno,
                });
                return None;
            }
        };
        self.cpu -= cost;
        self.stats.syscalls += 1;
        let pid = self.player;
        let from = self.player_pos();
        match (sys, target) {
            (Syscall::Fork, _) => {
                let pos = self.free_neighbour(from)?;
                let give = if self.class == content::Class::Rust {
                    // Ownership is moved, not copied: it costs the parent nothing.
                    content::RUST_FORK_RSS
                } else {
                    let me = self.entity_mut(pid)?;
                    let give = me.rss / 4;
                    me.rss -= give;
                    give
                };
                let now = self.player().vruntime;
                let child = self.spawn(Kind::Child, pos, now);
                let c = self.entity_mut(child)?;
                c.ppid = pid;
                c.rss = give;
                c.rss_max = give;
                ev.push(Event::Forked {
                    child,
                    pos,
                    rss: give,
                });
            }
            (Syscall::Kill, Some(pos)) => {
                let victim = self.entity_at(pos)?;
                let (target, target_kind) = (victim.pid, victim.kind);
                let mut dmg = self
                    .rng
                    .range(content::KILL_DAMAGE.0, content::KILL_DAMAGE.1);
                let sigkill = self.sigkill > 0;
                if sigkill {
                    self.sigkill -= 1;
                    dmg *= content::SIGKILL_MULT;
                }
                ev.push(Event::Signalled {
                    target,
                    target_kind,
                    dmg,
                    from,
                    pos,
                    sigkill,
                });
                self.apply(target, dmg, pid, Kind::Player, ev);
            }
            (Syscall::Mmap, Some(pos)) => {
                let was_wall = self.map.tiles[pos] == Tile::Wall;
                // Reclaimed ground comes back a run at a time: the mapping
                // carries on in a straight line over whatever void follows.
                // A wall is one page, and no more.
                let from = self.player_pos();
                let (dx, dy) = (pos.x - from.x, pos.y - from.y);
                let step = Pos::new(dx.signum(), dy.signum());
                // Only along one of the eight straight lines from the
                // player: an off-line target is a single page.
                let straight = dx == 0 || dy == 0 || dx.abs() == dy.abs();
                let mut cells = vec![pos];
                while !was_wall && straight && cells.len() < content::MMAP_RUN {
                    let last = cells[cells.len() - 1];
                    let next = Pos::new(last.x + step.x, last.y + step.y);
                    let void = self.map.interior(next)
                        && self.map.tiles[next] == Tile::Void
                        && self.entity_at(next).is_none();
                    if !void {
                        break;
                    }
                    cells.push(next);
                }
                for &cell in &cells {
                    self.map.tiles[cell] = Tile::Floor;
                    self.map.seen[cell] = true;
                    self.map.last_used[cell] = self.tick;
                    // A freshly mapped page is memory in use.
                    self.kmem_q += 1;
                }
                let addr = self.addr(pos);
                ev.push(Event::Mapped {
                    pos,
                    addr,
                    was_wall,
                    pages: cells.len() as u32,
                });
                ev.extend(cells[1..].iter().map(|&pos| Event::MappedAlso { pos }));
            }
            (Syscall::Madvise, _) => {
                let me = self.entity_mut(pid)?;
                let dropped = (me.rss / 4).max(4).min(me.rss - 1);
                me.rss -= dropped;
                let rss = me.rss;
                ev.push(Event::Madvised { dropped, rss });
            }
            (Syscall::Nice, _) => {
                self.boost = content::NICE_TICKS;
                self.refresh_nice();
                ev.push(Event::Boosted { ticks: self.boost });
            }
            (Syscall::Mlock, _) => {
                let cells = self.mlock_cells();
                for &p in &cells {
                    self.map.locked[p] = true;
                }
                ev.push(Event::Locked { cells });
            }
            (Syscall::Pipe, Some(to)) => {
                self.entity_mut(pid)?.pos = to;
                ev.push(Event::Piped { from, to });
                self.collect(to, ev);
            }
            (Syscall::Sigaction, _) => {
                self.handlers =
                    (self.handlers + content::HANDLERS_PER_CALL).min(content::HANDLERS_MAX);
                ev.push(Event::Handler {
                    handlers: self.handlers,
                });
            }
            (Syscall::Ptrace, Some(pos)) => {
                let victim = self.entity_at(pos)?.pid;
                let v = self.entity_mut(victim)?;
                v.puppet = content::PUPPET_TURNS;
                v.awake = true;
                let kind = v.kind;
                ev.push(Event::Traced {
                    pid: victim,
                    kind,
                    pos,
                });
            }
            (Syscall::Dup2, Some(pos)) => {
                let other = self.entity_at(pos)?.pid;
                let kind = self.entity(other)?.kind;
                self.entity_mut(other)?.pos = from;
                self.entity_mut(pid)?.pos = pos;
                ev.push(Event::Swapped {
                    pid: other,
                    kind,
                    a: from,
                    b: pos,
                });
                self.collect(pos, ev);
            }
            (Syscall::Exec, _) => {
                let base = self.class.spec().rss;
                let me = self.entity_mut(pid)?;
                me.rss = base;
                me.rss_max = base;
                self.boost = 0;
                self.slow = 0;
                self.handlers = 0;
                self.swapped = 0;
                self.sigkill = 0;
                self.execed = true;
                // Close-on-exec.
                self.fds = [None; content::FD_SLOTS];
                // A new image has no children. The old ones are reparented
                // to init, and they hold a grudge.
                let mut orphaned = self.dead_children.len() as u32;
                self.dead_children.clear();
                let orphan = Kind::Orphan.proto();
                for e in &mut self.entities {
                    if e.kind == Kind::Child {
                        e.kind = Kind::Orphan;
                        e.ppid = 0;
                        e.nice = orphan.nice;
                        e.awake = true;
                        orphaned += 1;
                    }
                }
                self.refresh_nice();
                ev.push(Event::Execed {
                    rss: base,
                    orphaned,
                });
                self.pick_up_fd_underfoot(ev);
            }
            (Syscall::Wait, _) => {
                let reaped = self.dead_children.len() as u32;
                let back: i32 = self.dead_children.drain(..).map(|rss| rss / 2).sum();
                let me = self.entity_mut(pid)?;
                let regained = back.min(me.rss_max - me.rss).max(0);
                me.rss += regained;
                ev.push(Event::Waited { reaped, regained });
            }
            (
                Syscall::Kill | Syscall::Mmap | Syscall::Pipe | Syscall::Ptrace | Syscall::Dup2,
                None,
            ) => {
                return None;
            }
        }
        Some(ACTION_COST)
    }

    // ---- file descriptors --------------------------------------------------

    /// Whether the item in a slot could be used right now.
    pub fn check_fd(&self, slot: u8, target: Option<Pos>) -> Result<FdItem, Errno> {
        let item = self
            .fds
            .get(usize::from(slot))
            .copied()
            .flatten()
            .ok_or(Errno::Ebadf)?;
        let me = self.player();
        match item {
            FdItem::CoreDump => return Err(Errno::Einval),
            FdItem::DevNull => {
                let e = self.seen_process(target, item.range())?;
                if e.is_friend() {
                    return Err(Errno::Einval);
                }
            }
            FdItem::DevZero => {
                if me.rss >= me.rss_max {
                    return Err(Errno::Einval);
                }
            }
            FdItem::Swapfile => {
                if me.rss < content::MADVISE_MIN_RSS {
                    return Err(Errno::Enomem);
                }
            }
            FdItem::DevUrandom | FdItem::CapKill => {}
        }
        Ok(item)
    }

    /// Cells the item in a slot could be aimed at, nearest first.
    pub fn fd_targets(&self, slot: u8) -> Vec<Pos> {
        let Some(item) = self.fds.get(usize::from(slot)).copied().flatten() else {
            return Vec::new();
        };
        if item.range() == 0 {
            return Vec::new();
        }
        self.cells_within(item.range(), |p| self.check_fd(slot, Some(p)).is_ok())
    }

    pub(super) fn use_fd(
        &mut self,
        slot: u8,
        target: Option<Pos>,
        ev: &mut Vec<Event>,
    ) -> Option<u32> {
        let item = match self.check_fd(slot, target) {
            Ok(item) => item,
            Err(errno) => {
                let call = self
                    .fds
                    .get(usize::from(slot))
                    .copied()
                    .flatten()
                    .map_or("read", |i| i.name());
                ev.push(Event::Errno { call, errno });
                return None;
            }
        };
        self.fds[usize::from(slot)] = None;
        self.stats.items_used += 1;
        let pid = self.player;
        match item {
            FdItem::DevNull => {
                let victim = self.entity_at(target?)?;
                let (target, kind, pos, rss) = (victim.pid, victim.kind, victim.pos, victim.rss);
                let too_big =
                    kind.is_boss() || (rss > content::DEV_NULL_DAMAGE && !kind.invulnerable());
                if too_big {
                    let dmg = content::DEV_NULL_DAMAGE;
                    ev.push(Event::Hit {
                        attacker: pid,
                        attacker_kind: Kind::Player,
                        target,
                        target_kind: kind,
                        dmg,
                        pos,
                    });
                    self.apply(target, dmg, pid, Kind::Player, ev);
                } else {
                    ev.push(Event::Deleted {
                        pid: target,
                        kind,
                        pos,
                    });
                    if kind.faction() == content::Faction::Hostile {
                        self.stats.kills += 1;
                    }
                    self.remove(target, Removal::Deleted, ev);
                }
            }
            FdItem::DevZero => {
                let me = self.entity_mut(pid)?;
                let gained = me.rss_max - me.rss;
                me.rss = me.rss_max;
                let rss = me.rss;
                ev.push(Event::Zeroed { gained, rss });
            }
            FdItem::DevUrandom => {
                let seen: Vec<_> = self
                    .entities
                    .iter()
                    .filter(|e| e.is_hostile() && self.map.is_visible(e.pos))
                    .map(|e| e.pid)
                    .collect();
                ev.push(Event::Scrambled {
                    count: seen.len() as u32,
                });
                for victim in seen {
                    let dmg = self
                        .rng
                        .range(content::URANDOM_DAMAGE.0, content::URANDOM_DAMAGE.1);
                    self.apply(victim, dmg, pid, Kind::Player, ev);
                    self.scatter(victim, ev);
                }
            }
            FdItem::Swapfile => {
                let me = self.entity_mut(pid)?;
                let amount = me.rss / 2;
                me.rss -= amount;
                let rss = me.rss;
                self.swapped += amount;
                ev.push(Event::SwappedOut { amount, rss });
            }
            FdItem::CapKill => {
                self.sigkill = content::CAP_KILL_CHARGES;
                ev.push(Event::CapArmed {
                    charges: self.sigkill,
                });
            }
            FdItem::CoreDump => return None,
        }
        // A slot is free now: take whatever was left underfoot for want of one.
        if !self.is_over() {
            self.pick_up_fd_underfoot(ev);
        }
        Some(ACTION_COST)
    }

    /// Picks up a file descriptor item lying where the player stands, if
    /// there is one. It can be there because the table was full on arrival.
    fn pick_up_fd_underfoot(&mut self, ev: &mut Vec<Event>) {
        let here = self.player_pos();
        if matches!(
            self.pickup_at(here).map(|p| p.loot),
            Some(content::Loot::Fd(_))
        ) {
            self.collect(here, ev);
        }
    }

    /// Throws a process to a random free cell within four steps.
    fn scatter(&mut self, pid: crate::entity::Pid, ev: &mut Vec<Event>) {
        let Some(e) = self.entity(pid) else { return };
        if e.kind.stationary() || e.kind.is_boss() {
            return;
        }
        let (kind, from) = (e.kind, e.pos);
        for _ in 0..8 {
            let to = Pos::new(
                from.x + self.rng.range(-4, 4),
                from.y + self.rng.range(-4, 4),
            );
            if to != from && self.map.passable(to) && self.entity_at(to).is_none() {
                if let Some(e) = self.entity_mut(pid) {
                    e.pos = to;
                }
                let addr = self.addr(to);
                ev.push(Event::Teleported {
                    pid,
                    kind,
                    from,
                    to,
                    addr,
                });
                return;
            }
        }
    }
}
