//! Arenas: rooms joined by corridors, built for deathmatch.
//!
//! The graded levels are mazes: all dead ends and blind corners, which make a
//! poor fight. An arena is a set of rooms (big ones for long fights, small
//! ones for close quarters, some with pillars for cover) joined by corridors.
//! The corridors start as a spanning tree, so everything connects, and then
//! gain extra links until no corridor is a bridge: every room has at least
//! two ways in and every fight has a way around.
//!
//! Every arena is symmetric, either a half turn about the centre or a
//! left-right mirror, and so is the placement of spawns and pickups, so no
//! side of the map is better than the other.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use super::map::{Map, PickupKind, PickupSpot, Theme};
use super::rng::Rng;
use super::weapons::Weapon;
use crate::maze::Maze;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArenaSize {
    Small,
    Medium,
    Large,
}

pub const ALL_ARENA_SIZES: [ArenaSize; 3] = [ArenaSize::Small, ArenaSize::Medium, ArenaSize::Large];

impl ArenaSize {
    /// Cells per side. Odd, so the centre is a single cell.
    pub fn side(self) -> usize {
        match self {
            ArenaSize::Small => 21,
            ArenaSize::Medium => 29,
            ArenaSize::Large => 37,
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            ArenaSize::Small => "small",
            ArenaSize::Medium => "medium",
            ArenaSize::Large => "large",
        }
    }

    pub fn from_code(code: &str) -> Option<ArenaSize> {
        ALL_ARENA_SIZES.iter().copied().find(|s| s.code() == code)
    }
}

/// The grid of an arena. Deterministic in `seed`.
pub fn generate_arena(size: ArenaSize, seed: u64) -> Maze {
    Plan::build(size, seed).maze
}

/// A complete playable map: grid, theme, spawns, pickups and props.
/// Deterministic in `seed`.
pub fn arena_map(size: ArenaSize, seed: u64, theme: Theme) -> Map {
    let plan = Plan::build(size, seed);
    let mut map = Map {
        name: format!("Arena {} {seed}", size.code()),
        maze: plan.maze.clone(),
        theme,
        spawns: Vec::new(),
        pickups: Vec::new(),
        props: Vec::new(),
    };
    plan.place_items(&mut map, seed);
    map.decorate(seed);
    map
}

/// A rectangle of floor, `x..x+w` by `y..y+h`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Room {
    x: i32,
    y: i32,
    w: i32,
    h: i32,
}

impl Room {
    fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }

    /// Cells of rock between two rooms along the axis that separates them;
    /// negative when they overlap.
    fn gap(&self, other: &Room) -> i32 {
        let gx = (other.x - (self.x + self.w)).max(self.x - (other.x + other.w));
        let gy = (other.y - (self.y + self.h)).max(self.y - (other.y + other.h));
        gx.max(gy)
    }

    fn centre(&self) -> (i32, i32) {
        (self.x + self.w / 2, self.y + self.h / 2)
    }

    fn area(&self) -> i32 {
        self.w * self.h
    }

    fn cells(&self) -> impl Iterator<Item = (i32, i32)> + '_ {
        (self.y..self.y + self.h).flat_map(move |y| (self.x..self.x + self.w).map(move |x| (x, y)))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Symmetry {
    /// Rotated 180 degrees about the centre cell.
    HalfTurn,
    /// Mirrored across the middle column.
    Mirror,
}

impl Symmetry {
    fn cell(self, side: i32, (x, y): (i32, i32)) -> (i32, i32) {
        match self {
            Symmetry::HalfTurn => (side - 1 - x, side - 1 - y),
            Symmetry::Mirror => (side - 1 - x, y),
        }
    }

    fn room(self, side: i32, r: Room) -> Room {
        let x = side - r.x - r.w;
        let y = match self {
            Symmetry::HalfTurn => side - r.y - r.h,
            Symmetry::Mirror => r.y,
        };
        Room { x, y, ..r }
    }
}

/// Rooms keep at least this much rock between them, so a doorway is a real
/// doorway and not two rooms bleeding into one.
const MIN_GAP: i32 = 2;
/// Extra cost of a turn when routing a corridor: fewer bends, longer
/// sightlines.
const TURN_COST: u32 = 4;
const DIRS: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

struct Plan {
    side: i32,
    sym: Symmetry,
    maze: Maze,
    /// Room 0 is the central one, which is its own mirror image.
    rooms: Vec<Room>,
    /// Index of each room's mirror image (itself for self-symmetric rooms).
    twin: Vec<usize>,
    /// Per-cell routing noise, so corridors do not all hug the same lines.
    noise: Vec<u32>,
    /// Cells a corridor must not use (while routing around a chokepoint).
    forbidden: Vec<(i32, i32)>,
}

impl Plan {
    fn build(size: ArenaSize, seed: u64) -> Plan {
        let side = size.side() as i32;
        // Mix the size in, so seed 1 small and seed 1 large are unrelated.
        let mut rng = Rng::new(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ side as u64);
        let sym = if rng.below(2) == 0 {
            Symmetry::HalfTurn
        } else {
            Symmetry::Mirror
        };
        let noise = (0..side * side).map(|_| rng.below(3) as u32).collect();
        let mut plan = Plan {
            side,
            sym,
            maze: Maze::solid(side as usize, side as usize),
            rooms: Vec::new(),
            twin: Vec::new(),
            noise,
            forbidden: Vec::new(),
        };
        plan.place_rooms(size, &mut rng);
        for i in 0..plan.rooms.len() {
            let room = plan.rooms[i];
            for cell in room.cells() {
                plan.open(cell);
            }
        }
        for (a, b, wide) in plan.choose_corridors(size, &mut rng) {
            plan.dig(a, b, wide);
        }
        plan.prune_dead_ends();
        plan.remove_chokepoints();
        plan.add_second_exits();
        // Last, so no corridor is ever routed through a pillar.
        plan.add_pillars(&mut rng);
        plan
    }

    fn twin_cell(&self, cell: (i32, i32)) -> (i32, i32) {
        self.sym.cell(self.side, cell)
    }

    fn inside(&self, (x, y): (i32, i32)) -> bool {
        x > 0 && y > 0 && x < self.side - 1 && y < self.side - 1
    }

    fn is_open(&self, (x, y): (i32, i32)) -> bool {
        !self.maze.is_wall(x, y)
    }

    /// Carve a cell and its mirror image; the border is never opened.
    fn open(&mut self, cell: (i32, i32)) {
        if !self.inside(cell) {
            return;
        }
        let twin = self.twin_cell(cell);
        self.maze.set_wall(cell.0, cell.1, false);
        self.maze.set_wall(twin.0, twin.1, false);
    }

    fn fill(&mut self, cell: (i32, i32)) {
        let twin = self.twin_cell(cell);
        self.maze.set_wall(cell.0, cell.1, true);
        self.maze.set_wall(twin.0, twin.1, true);
    }

    fn room_at(&self, cell: (i32, i32)) -> Option<usize> {
        self.rooms.iter().position(|r| r.contains(cell))
    }

    fn fits(&self, room: &Room) -> bool {
        room.x >= 1 && room.y >= 1 && room.x + room.w < self.side && room.y + room.h < self.side
    }

    fn place_rooms(&mut self, size: ArenaSize, rng: &mut Rng) {
        let side = self.side;
        // The central room holds the prize, so it is always a real room.
        let odd = |rng: &mut Rng, low: i32, high: i32| low + 2 * rng.below(((high - low) / 2 + 1) as usize) as i32;
        let (cw, ch) = match size {
            ArenaSize::Small => (odd(rng, 5, 7), 5),
            ArenaSize::Medium => (7, odd(rng, 5, 7)),
            ArenaSize::Large => (odd(rng, 7, 9), odd(rng, 7, 9)),
        };
        let (cw, ch) = if rng.below(2) == 0 { (cw, ch) } else { (ch, cw) };
        self.rooms.push(Room {
            x: (side - cw) / 2,
            y: (side - ch) / 2,
            w: cw,
            h: ch,
        });
        self.twin.push(0);

        // Weights of small (4-5), medium (5-6), large rooms and halls (long
        // and thin: railgun lanes). A 3x3 room is too small to fight in.
        let (weights, large): ([usize; 4], (i32, i32)) = match size {
            ArenaSize::Small => ([40, 45, 10, 5], (6, 7)),
            ArenaSize::Medium => ([25, 40, 25, 10], (6, 8)),
            ArenaSize::Large => ([20, 35, 35, 10], (7, 9)),
        };
        let interior = (side - 2) * (side - 2);
        let target = interior * 46 / 100;
        let mut covered: i32 = self.rooms[0].area();
        let mut misses = 0;

        // Best-candidate packing: of a batch of random rooms, keep the one
        // that sits snug against its neighbours (a gap of 2 or 3: room for a
        // doorway, no wasted rock). Big rooms go in first while there is
        // space for them.
        let mut round = 0;
        while covered < target && misses < 12 {
            round += 1;
            let mut best: Option<(i32, Room)> = None;
            for _ in 0..40 {
                let class = if round <= 2 { 2 } else { pick_weighted(rng, &weights) };
                let span = |rng: &mut Rng, low: i32, high: i32| low + rng.below((high - low + 1) as usize) as i32;
                let (mut w, mut h) = match class {
                    0 => (span(rng, 4, 5), span(rng, 4, 5)),
                    1 => (span(rng, 5, 6), span(rng, 4, 6)),
                    2 => (span(rng, large.0, large.1), span(rng, large.0 - 1, large.1)),
                    _ => (3, span(rng, 6, 9)),
                };
                if rng.below(2) == 0 {
                    std::mem::swap(&mut w, &mut h);
                }
                let mut room = Room {
                    x: 1 + rng.below((side - 1 - w) as usize) as i32,
                    y: 1 + rng.below((side - 1 - h) as usize) as i32,
                    w,
                    h,
                };
                // Mirrored maps also get rooms on the axis now and then, so
                // the middle column is not one long wall.
                if self.sym == Symmetry::Mirror && w % 2 == 1 && rng.below(4) == 0 {
                    room.x = (side - w) / 2;
                }
                // A room too close to its own mirror image straddles the
                // axis instead: that is how the middle column gets filled.
                if self.sym == Symmetry::Mirror && self.sym.room(side, room).gap(&room) < MIN_GAP {
                    room.w -= 1 - room.w % 2;
                    room.x = (side - room.w) / 2;
                }
                let twin = self.sym.room(side, room);
                let nearest = self.rooms.iter().map(|r| r.gap(&room)).min().unwrap_or(side);
                let self_gap = if twin == room { side } else { twin.gap(&room) };
                if !self.fits(&room) || nearest < MIN_GAP || self_gap < MIN_GAP {
                    continue;
                }
                // Hugging the border is as good as hugging a room.
                let border = [room.x - 1, room.y - 1, side - 1 - room.x - room.w, side - 1 - room.y - room.h]
                    .into_iter()
                    .min()
                    .unwrap_or(0);
                let snug = (nearest.min(self_gap) - 2).abs().min(border.max(0) + 1);
                let score = snug * 100 - room.area();
                if best.is_none_or(|(s, _)| score < s) {
                    best = Some((score, room));
                }
            }
            let Some((_, room)) = best else {
                misses += 1;
                continue;
            };
            let twin = self.sym.room(side, room);
            let index = self.rooms.len();
            self.rooms.push(room);
            covered += room.area();
            if twin == room {
                self.twin.push(index);
            } else {
                self.rooms.push(twin);
                self.twin.push(index + 1);
                self.twin.push(index);
                covered += twin.area();
            }
        }
    }

    /// Room pairs to join, and whether each corridor is two cells wide. Each
    /// pair also joins its mirror image, since `dig` carves symmetrically.
    fn choose_corridors(&self, size: ArenaSize, rng: &mut Rng) -> Vec<(usize, usize, bool)> {
        let n = self.rooms.len();
        let mut candidates: Vec<(u32, usize, usize)> = Vec::new();
        for a in 0..n {
            for b in a + 1..n {
                let (ra, rb) = (self.rooms[a], self.rooms[b]);
                let (ca, cb) = (ra.centre(), rb.centre());
                let reach = ((ca.0 - cb.0).abs() + (ca.1 - cb.1).abs()) as u32;
                let weight = ra.gap(&rb).max(0) as u32 * 4 + reach + rng.below(6) as u32;
                candidates.push((weight, a, b));
            }
        }
        candidates.sort_unstable();

        let mut graph = RoomGraph::new(n);
        let mut chosen = Vec::new();
        let join = |graph: &mut RoomGraph, chosen: &mut Vec<(usize, usize)>, a: usize, b: usize| {
            let (ta, tb) = (self.twin[a], self.twin[b]);
            graph.link(a, b);
            graph.link(ta, tb);
            chosen.push((a, b));
        };

        // Spanning tree first (Kruskal), so everything connects.
        let mut dsu: Vec<usize> = (0..n).collect();
        fn find(dsu: &mut [usize], i: usize) -> usize {
            let mut i = i;
            while dsu[i] != i {
                dsu[i] = dsu[dsu[i]];
                i = dsu[i];
            }
            i
        }
        for &(_, a, b) in &candidates {
            if find(&mut dsu, a) != find(&mut dsu, b) {
                join(&mut graph, &mut chosen, a, b);
                for (u, v) in [(a, b), (self.twin[a], self.twin[b])] {
                    let (ru, rv) = (find(&mut dsu, u), find(&mut dsu, v));
                    dsu[ru] = rv;
                }
            }
        }

        // Then loops: short links between rooms that are far apart in the
        // tree make the best ones (a triangle of three rooms adds little).
        let extra = match size {
            ArenaSize::Small => n / 4 + 1,
            ArenaSize::Medium => n / 3 + 1,
            ArenaSize::Large => n / 3 + 2,
        };
        let short = (self.side as u32) * 3 / 4;
        let mut added = 0;
        for &(weight, a, b) in &candidates {
            if added >= extra {
                break;
            }
            if weight <= short && !graph.linked(a, b) && graph.hops(a, b) >= 3 {
                join(&mut graph, &mut chosen, a, b);
                added += 1;
            }
        }

        // Finally no bridges: a corridor whose loss would split the map is a
        // chokepoint, and a room behind it has only one way in.
        for _ in 0..4 * n {
            let Some((a, b)) = graph.bridge() else {
                break;
            };
            let side_a = graph.component_without(a, (a, b));
            let fix = candidates
                .iter()
                .find(|&&(_, u, v)| side_a[u] != side_a[v] && !graph.linked(u, v) && (u, v) != (a.min(b), a.max(b)));
            match fix {
                Some(&(_, u, v)) => join(&mut graph, &mut chosen, u, v),
                None => break,
            }
        }

        let wide_percent = match size {
            ArenaSize::Small => 15,
            ArenaSize::Medium => 20,
            ArenaSize::Large => 25,
        };
        chosen
            .into_iter()
            .map(|(a, b)| (a, b, rng.below(100) < wide_percent))
            .collect()
    }

    /// Cost of stepping onto `cell` while routing from room `a` to room
    /// `b`, or None where a corridor may never go.
    fn step_cost(&self, cell: (i32, i32), a: usize, b: usize) -> Option<u32> {
        if !self.inside(cell) || self.forbidden.contains(&cell) {
            return None;
        }
        if let Some(room) = self.room_at(cell) {
            // Cutting through a third room merges two routes into one;
            // allowed, but a corridor of its own is preferred.
            return Some(if room == a || room == b { 1 } else { 14 });
        }
        // Running along a room's wall would eat the wall; crossing it (a
        // doorway) costs one step of this.
        let beside_room = self.rooms.iter().any(|r| {
            let grown = Room {
                x: r.x - 1,
                y: r.y - 1,
                w: r.w + 2,
                h: r.h + 2,
            };
            grown.contains(cell)
        });
        // Sharing or hugging another corridor turns two routes into one
        // chokepoint or one blob; crossing it is fine.
        let beside_corridor = DIRS.iter().any(|&(dx, dy)| {
            let next = (cell.0 + dx, cell.1 + dy);
            self.is_open(next) && self.room_at(next).is_none()
        });
        let noise = self.noise[(cell.1 * self.side + cell.0) as usize];
        let base = match (self.is_open(cell), beside_room) {
            (true, false) => 5,
            (true, true) => 6,
            (false, false) => 3 + noise,
            (false, true) => 9,
        };
        Some(base + if beside_corridor { 3 } else { 0 })
    }

    /// Carve a corridor from room `a` to room `b` (and its mirror image)
    /// along the cheapest route: Dijkstra over (cell, heading) so turns cost.
    fn dig(&mut self, a: usize, b: usize, wide: bool) {
        let side = self.side;
        let index = |(x, y): (i32, i32), d: usize| ((y * side + x) as usize) * 4 + d;
        let mut best = vec![u32::MAX; (side * side * 4) as usize];
        let mut from = vec![usize::MAX; best.len()];
        let mut queue = BinaryHeap::new();
        for cell in self.rooms[a].cells().filter(|c| !self.forbidden.contains(c)) {
            for d in 0..4 {
                best[index(cell, d)] = 0;
                queue.push(Reverse((0u32, index(cell, d))));
            }
        }
        let mut end = None;
        while let Some(Reverse((cost, state))) = queue.pop() {
            if cost > best[state] {
                continue;
            }
            let (cell_index, heading) = (state / 4, state % 4);
            let cell = ((cell_index as i32) % side, (cell_index as i32) / side);
            if self.rooms[b].contains(cell) {
                end = Some(state);
                break;
            }
            for (d, &(dx, dy)) in DIRS.iter().enumerate() {
                let next = (cell.0 + dx, cell.1 + dy);
                let Some(step) = self.step_cost(next, a, b) else {
                    continue;
                };
                let turn = if d == heading || self.rooms[a].contains(cell) { 0 } else { TURN_COST };
                let total = cost + step + turn;
                let to = index(next, d);
                if total < best[to] {
                    best[to] = total;
                    from[to] = state;
                    queue.push(Reverse((total, to)));
                }
            }
        }

        // Only a forbidden zone can leave no route; then there is no corridor.
        let Some(mut state) = end else {
            return;
        };
        loop {
            let cell_index = (state / 4) as i32;
            let cell = (cell_index % side, cell_index / side);
            self.open(cell);
            if wide {
                // The second lane sits to the right of the direction of travel.
                let (dx, dy) = DIRS[state % 4];
                self.open((cell.0 - dy, cell.1 + dx));
            }
            if from[state] == usize::MAX {
                break;
            }
            state = from[state];
        }
    }

    /// The room graph has no bridge, but two corridors can still share a
    /// stretch and make it a chokepoint. Find any cell whose loss splits the
    /// map and route a fresh corridor around it, between the nearest rooms
    /// on either side.
    fn remove_chokepoints(&mut self) {
        for _ in 0..16 {
            let Some(cut) = self.find_cut() else {
                return;
            };
            let mut probe = self.maze.clone();
            probe.set_wall(cut.0, cut.1, true);
            let start = DIRS
                .iter()
                .map(|&(dx, dy)| (cut.0 + dx, cut.1 + dy))
                .find(|&c| self.is_open(c))
                .expect("a cut cell has open neighbours");
            let near = reachable(&probe, start);
            let on_near = |r: &Room| {
                r.cells()
                    .find(|&c| c != cut)
                    .is_some_and(|c| near[(c.1 * self.side + c.0) as usize])
            };
            let mut best: Option<(i32, usize, usize)> = None;
            for (i, ri) in self.rooms.iter().enumerate() {
                for (j, rj) in self.rooms.iter().enumerate() {
                    if on_near(ri) && !on_near(rj) && best.is_none_or(|b| ri.gap(rj) < b.0) {
                        best = Some((ri.gap(rj), i, j));
                    }
                }
            }
            let Some((_, a, b)) = best else {
                return;
            };
            self.forbidden = vec![cut, self.twin_cell(cut)];
            self.dig(a, b, false);
            self.forbidden.clear();
            self.prune_dead_ends();
        }
    }

    /// Doorways of a room: groups of open cells in the ring just outside it.
    /// Diagonal ring corners never connect to the room, so they are skipped.
    fn exits(&self, room: &Room) -> Vec<Vec<(i32, i32)>> {
        let ring: Vec<(i32, i32)> = (room.x..room.x + room.w)
            .flat_map(|x| [(x, room.y - 1), (x, room.y + room.h)])
            .chain((room.y..room.y + room.h).flat_map(|y| [(room.x - 1, y), (room.x + room.w, y)]))
            .filter(|&c| self.is_open(c))
            .collect();
        let mut groups: Vec<Vec<(i32, i32)>> = Vec::new();
        for cell in ring {
            let touching: Vec<usize> = (0..groups.len())
                .filter(|&g| groups[g].iter().any(|c| (c.0 - cell.0).abs() + (c.1 - cell.1).abs() == 1))
                .collect();
            let mut merged = vec![cell];
            for &g in touching.iter().rev() {
                merged.extend(groups.remove(g));
            }
            groups.push(merged);
        }
        groups
    }

    /// A room with one way in is a death trap, however wide the doorway.
    /// Give each such room a second door, away from the first, leading to
    /// the nearest other room.
    fn add_second_exits(&mut self) {
        for i in 0..self.rooms.len() {
            let room = self.rooms[i];
            let exits = self.exits(&room);
            if exits.len() >= 2 {
                continue;
            }
            let Some(target) = (0..self.rooms.len())
                .filter(|&j| j != i)
                .min_by_key(|&j| (room.gap(&self.rooms[j]), j))
            else {
                continue;
            };
            // Keep the new door out of the old doorway and its neighbours.
            let mut forbidden = Vec::new();
            for &(x, y) in exits.iter().flatten() {
                for dy in -2..=2 {
                    for dx in -2..=2 {
                        let cell = (x + dx, y + dy);
                        if self.room_at(cell).is_none() {
                            forbidden.push(cell);
                        }
                    }
                }
            }
            let twins: Vec<(i32, i32)> = forbidden.iter().map(|&c| self.twin_cell(c)).collect();
            forbidden.extend(twins);
            self.forbidden = forbidden;
            self.dig(i, target, false);
            self.forbidden.clear();
        }
        self.prune_dead_ends();
        self.remove_chokepoints();
    }

    /// The first open cell whose removal disconnects the map. Room cells
    /// count too: two doorways meeting at one room corner are one way in.
    fn find_cut(&self) -> Option<(i32, i32)> {
        let mut probe = self.maze.clone();
        for (x, y) in self.maze.open_cells() {
            let cell = (x as i32, y as i32);
            probe.set_wall(cell.0, cell.1, true);
            let split = !probe.is_connected();
            probe.set_wall(cell.0, cell.1, false);
            if split {
                return Some(cell);
            }
        }
        None
    }

    /// Pillars for cover in the bigger rooms. A pillar only goes where all
    /// eight neighbours are open, so it can never cut a path.
    fn add_pillars(&mut self, rng: &mut Rng) {
        for i in 0..self.rooms.len() {
            if self.twin[i] < i {
                continue; // placed with its twin
            }
            let room = self.rooms[i];
            if room.w.min(room.h) < 5 {
                continue;
            }
            let (w, h) = (room.w, room.h);
            let corners = |inset: i32| vec![(inset, inset), (w - 1 - inset, inset), (inset, h - 1 - inset), (w - 1 - inset, h - 1 - inset)];
            // A centre pillar would take the central room's prize cell.
            let centre_ok = i != 0 && w % 2 == 1 && h % 2 == 1;
            // Many rooms stay open on purpose: they are for long fights.
            let pattern = match (w.min(h), rng.below(6)) {
                (5, 0 | 1) if centre_ok => vec![(w / 2, h / 2)],
                (6, 0) | (7.., 0) => corners(1),
                (7.., 1) => corners(2),
                (6.., 2) if w >= 7 => vec![(2, h / 2), (w - 3, h / 2)],
                (6.., 2) if h >= 7 => vec![(w / 2, 2), (w / 2, h - 3)],
                (6.., 3) if centre_ok => vec![(w / 2, h / 2)],
                _ => Vec::new(),
            };
            for (px, py) in pattern {
                let cell = (room.x + px, room.y + py);
                let clear = (-1..=1).all(|dy| (-1..=1).all(|dx| (dx, dy) == (0, 0) || self.is_open((cell.0 + dx, cell.1 + dy))));
                if clear {
                    self.fill(cell);
                }
            }
        }
    }

    /// A second lane or a route that grazed a corner can leave a stub; fill
    /// stubs until none is left. Filling a dead end never disconnects.
    fn prune_dead_ends(&mut self) {
        loop {
            let stubs: Vec<(i32, i32)> = self
                .maze
                .open_cells()
                .into_iter()
                .map(|(x, y)| (x as i32, y as i32))
                .filter(|&(x, y)| {
                    self.room_at((x, y)).is_none() && DIRS.iter().filter(|(dx, dy)| self.maze.is_wall(x + dx, y + dy)).count() >= 3
                })
                .collect();
            if stubs.is_empty() {
                break;
            }
            for cell in stubs {
                self.fill(cell);
            }
        }
    }

    /// Symmetric placement: the prize on the centre cell, power weapons in
    /// the biggest rooms, spawns spread out and away from the power items,
    /// everything else filling the gaps. Every item has its mirror twin.
    fn place_items(&self, map: &mut Map, seed: u64) {
        let mut rng = Rng::new(seed ^ 0x5A5A_1234_ABCD_0001);
        let open: Vec<(i32, i32)> = self.maze.open_cells().into_iter().map(|(x, y)| (x as i32, y as i32)).collect();
        let openness = |(x, y): (i32, i32)| {
            (-1..=1)
                .flat_map(|dy| (-1..=1).map(move |dx| (dx, dy)))
                .filter(|&(dx, dy)| self.is_open((x + dx, y + dy)))
                .count()
        };
        let mut pickups: Vec<PickupSpot> = Vec::new();
        let put = |pickups: &mut Vec<PickupSpot>, kind: PickupKind, cell: (i32, i32)| {
            for c in [cell, self.twin_cell(cell)] {
                if !pickups.iter().any(|p| p.cell == (c.0 as u32, c.1 as u32)) {
                    pickups.push(PickupSpot {
                        kind,
                        cell: (c.0 as u32, c.1 as u32),
                    });
                }
            }
        };

        // The prize sits on the symmetry's fixed point in the central room,
        // visible from every door: whoever takes it is exposed.
        let central = self.rooms[0];
        let centre = (self.side / 2, central.y + central.h / 2);
        let (prize, second) = if rng.below(2) == 0 {
            (PickupKind::MegaHealth, PickupKind::Weapon(Weapon::Rocket))
        } else {
            (PickupKind::Weapon(Weapon::Rocket), PickupKind::MegaHealth)
        };
        put(&mut pickups, prize, centre);

        // The other power items go in the biggest rooms, as far from the
        // centre and from each other as the rooms allow.
        let mut powers = vec![centre];
        let mut used_rooms = vec![0usize];
        for kind in [second, PickupKind::Weapon(Weapon::Railgun)] {
            let pick = (1..self.rooms.len())
                .filter(|&i| !used_rooms.contains(&i) && !used_rooms.contains(&self.twin[i]))
                .max_by_key(|&i| {
                    let c = self.rooms[i].centre();
                    let far = powers
                        .iter()
                        .map(|p| (p.0 - c.0).abs() + (p.1 - c.1).abs())
                        .min()
                        .unwrap_or(0);
                    (self.rooms[i].area() * 2 + far * 3, Reverse(i))
                });
            let Some(i) = pick else {
                continue;
            };
            let room = self.rooms[i];
            let c = room.centre();
            let cell = room
                .cells()
                .filter(|&cell| self.is_open(cell))
                .max_by_key(|&cell| (openness(cell), Reverse((cell.0 - c.0).abs() + (cell.1 - c.1).abs()), Reverse(cell)))
                .unwrap_or(c);
            put(&mut pickups, kind, cell);
            powers.push(cell);
            powers.push(self.twin_cell(cell));
            used_rooms.push(i);
        }

        // Spawns: somewhere with room to turn around, never within reach of a power
        // item.
        let near_power = |cell: (i32, i32)| powers.iter().any(|p| (p.0 - cell.0).abs() <= 3 && (p.1 - cell.1).abs() <= 3);
        let roomy: Vec<(i32, i32)> = open.iter().copied().filter(|&c| openness(c) >= 6 && !near_power(c)).collect();
        let pool = if roomy.len() >= 24 { roomy } else { open.clone() };
        let taken: Vec<(i32, i32)> = pickups.iter().map(|p| (p.cell.0 as i32, p.cell.1 as i32)).collect();
        let count = (open.len() / 20).clamp(8, 16) & !1;
        // Spawns three cells apart where the map allows, closer where not.
        let spawns = [3, 2, 0]
            .into_iter()
            .map(|gap| self.spread_pairs(&pool, &taken, count, gap))
            .find(|s| s.len() >= 6)
            .unwrap_or_else(|| self.spread_pairs(&open, &taken, count, 0));
        map.spawns = spawns.iter().map(|&(x, y)| (x as f32 + 0.5, y as f32 + 0.5)).collect();

        // The rest in pairs, far from spawns and from each other.
        let mut wanted = vec![
            PickupKind::Weapon(Weapon::Shotgun),
            PickupKind::Weapon(Weapon::Smg),
            PickupKind::Armor,
        ];
        wanted.extend(std::iter::repeat_n(PickupKind::Health, (open.len() / 70).clamp(1, 3)));
        wanted.extend(std::iter::repeat_n(PickupKind::Ammo, (open.len() / 110).clamp(1, 2)));
        for kind in wanted {
            let mut avoid: Vec<(i32, i32)> = pickups.iter().map(|p| (p.cell.0 as i32, p.cell.1 as i32)).collect();
            avoid.extend(&spawns);
            let spaced = self.spread_pairs(&open, &avoid, 1, 3);
            let pick = if spaced.is_empty() { self.spread_pairs(&open, &avoid, 1, 0) } else { spaced };
            if let Some(&cell) = pick.first() {
                put(&mut pickups, kind, cell);
            }
        }
        map.pickups = pickups;
    }

    /// Farthest-point sampling that always takes a cell together with its
    /// mirror twin, so the result stays symmetric. `count` counts cells; it
    /// stops early rather than put two picks closer than `min_gap`.
    fn spread_pairs(&self, pool: &[(i32, i32)], avoid: &[(i32, i32)], count: usize, min_gap: i32) -> Vec<(i32, i32)> {
        let dist2 = |a: (i32, i32), b: (i32, i32)| (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2);
        let pool: Vec<(i32, i32)> = pool.iter().copied().filter(|c| !avoid.contains(c)).collect();
        let mut nearest: Vec<i32> = pool
            .iter()
            .map(|&c| avoid.iter().map(|&a| dist2(c, a)).min().unwrap_or(i32::MAX))
            .collect();
        let mut chosen: Vec<(i32, i32)> = Vec::new();
        while chosen.len() < count {
            let Some(pick) = (0..pool.len())
                .filter(|&i| nearest[i] >= 0 && !chosen.contains(&pool[i]))
                .max_by_key(|&i| (nearest[i], Reverse(i)))
            else {
                break;
            };
            let twin = self.twin_cell(pool[pick]);
            if !(chosen.is_empty() && avoid.is_empty()) && nearest[pick] < min_gap * min_gap {
                break;
            }
            // A pick right beside its own mirror image (near the axis) would
            // put two items side by side.
            let apart = dist2(pool[pick], twin);
            if apart != 0 && apart < min_gap * min_gap {
                nearest[pick] = -1;
                continue;
            }
            for cell in [pool[pick], twin] {
                if chosen.contains(&cell) || avoid.contains(&cell) {
                    continue;
                }
                chosen.push(cell);
                for (i, &c) in pool.iter().enumerate() {
                    nearest[i] = nearest[i].min(dist2(c, cell));
                }
            }
        }
        chosen
    }
}

/// An index into `weights`, chosen with probability proportional to it.
fn pick_weighted(rng: &mut Rng, weights: &[usize]) -> usize {
    let mut roll = rng.below(weights.iter().sum());
    for (i, &w) in weights.iter().enumerate() {
        if roll < w {
            return i;
        }
        roll -= w;
    }
    0
}

/// Open cells reachable from `start`, indexed `y * width + x`.
fn reachable(maze: &Maze, start: (i32, i32)) -> Vec<bool> {
    let width = maze.width as i32;
    let mut seen = vec![false; maze.width * maze.height];
    seen[(start.1 * width + start.0) as usize] = true;
    let mut stack = vec![start];
    while let Some((x, y)) = stack.pop() {
        for (dx, dy) in DIRS {
            let (nx, ny) = (x + dx, y + dy);
            if !maze.is_wall(nx, ny) && !seen[(ny * width + nx) as usize] {
                seen[(ny * width + nx) as usize] = true;
                stack.push((nx, ny));
            }
        }
    }
    seen
}

/// Which rooms the chosen corridors join, to find loops and bridges.
struct RoomGraph {
    links: Vec<Vec<usize>>,
}

impl RoomGraph {
    fn new(n: usize) -> RoomGraph {
        RoomGraph { links: vec![Vec::new(); n] }
    }

    fn link(&mut self, a: usize, b: usize) {
        if a != b && !self.linked(a, b) {
            self.links[a].push(b);
            self.links[b].push(a);
        }
    }

    fn linked(&self, a: usize, b: usize) -> bool {
        self.links[a].contains(&b)
    }

    /// Fewest corridors from `a` to `b`, usize::MAX when unreachable.
    fn hops(&self, a: usize, b: usize) -> usize {
        let mut depth = vec![usize::MAX; self.links.len()];
        depth[a] = 0;
        let mut queue = std::collections::VecDeque::from([a]);
        while let Some(r) = queue.pop_front() {
            for &next in &self.links[r] {
                if depth[next] == usize::MAX {
                    depth[next] = depth[r] + 1;
                    queue.push_back(next);
                }
            }
        }
        depth[b]
    }

    /// Rooms still reachable from `start` with the link `cut` removed.
    fn component_without(&self, start: usize, cut: (usize, usize)) -> Vec<bool> {
        let mut seen = vec![false; self.links.len()];
        seen[start] = true;
        let mut stack = vec![start];
        while let Some(r) = stack.pop() {
            for &next in &self.links[r] {
                let is_cut = (r, next) == cut || (next, r) == cut;
                if !is_cut && !seen[next] {
                    seen[next] = true;
                    stack.push(next);
                }
            }
        }
        seen
    }

    /// Any link whose removal disconnects its two rooms. A few dozen rooms
    /// at most, so the plain test per link is fast enough.
    fn bridge(&self) -> Option<(usize, usize)> {
        for a in 0..self.links.len() {
            for &b in &self.links[a] {
                if a < b && !self.component_without(a, (a, b))[b] {
                    return Some((a, b));
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEDS: std::ops::Range<u64> = 0..20;

    fn neighbours_open(maze: &Maze, x: i32, y: i32) -> usize {
        DIRS.iter().filter(|(dx, dy)| !maze.is_wall(x + dx, y + dy)).count()
    }

    fn sealed(maze: &Maze) -> bool {
        let (w, h) = (maze.width as i32, maze.height as i32);
        (0..w).all(|x| maze.is_wall(x, 0) && maze.is_wall(x, h - 1)) && (0..h).all(|y| maze.is_wall(0, y) && maze.is_wall(w - 1, y))
    }

    /// Open cells whose removal would disconnect the map (cut vertices).
    fn cut_cells(maze: &Maze) -> usize {
        let open = maze.open_cells();
        let mut cuts = 0;
        let mut copy = maze.clone();
        for &(x, y) in &open {
            copy.set_wall(x as i32, y as i32, true);
            if !copy.is_connected() {
                cuts += 1;
            }
            copy.set_wall(x as i32, y as i32, false);
        }
        cuts
    }

    #[test]
    fn arenas_are_connected_and_sealed_for_every_size_and_seed() {
        for size in ALL_ARENA_SIZES {
            for seed in SEEDS {
                let maze = generate_arena(size, seed);
                assert_eq!((maze.width, maze.height), (size.side(), size.side()));
                assert!(maze.is_connected(), "{size:?} seed {seed} is split");
                assert!(sealed(&maze), "{size:?} seed {seed} has a hole in the border");
                // No isolated floor either: every open cell leads somewhere.
                for (x, y) in maze.open_cells() {
                    assert!(neighbours_open(&maze, x as i32, y as i32) >= 1);
                }
            }
        }
    }

    #[test]
    fn the_same_seed_gives_the_same_arena_and_different_seeds_differ() {
        for size in ALL_ARENA_SIZES {
            assert_eq!(generate_arena(size, 7), generate_arena(size, 7));
            let a = arena_map(size, 7, Theme::Dungeon);
            let b = arena_map(size, 7, Theme::Dungeon);
            assert_eq!(a.spawns, b.spawns);
            assert_eq!(a.pickups, b.pickups);
            assert_eq!(a.props, b.props);
            let distinct: std::collections::HashSet<String> = SEEDS.map(|s| generate_arena(size, s).encode()).collect();
            assert!(distinct.len() >= 19, "{size:?}: only {} distinct arenas in 20 seeds", distinct.len());
        }
    }

    #[test]
    fn arenas_are_symmetric() {
        for size in ALL_ARENA_SIZES {
            for seed in SEEDS {
                let plan = Plan::build(size, seed);
                for (x, y) in plan.maze.open_cells() {
                    let (tx, ty) = plan.twin_cell((x as i32, y as i32));
                    assert!(!plan.maze.is_wall(tx, ty), "{size:?} seed {seed}: ({x},{y}) has no twin");
                }
            }
        }
    }

    #[test]
    fn arenas_have_rooms() {
        for size in ALL_ARENA_SIZES {
            for seed in SEEDS {
                let maze = generate_arena(size, seed);
                let open = maze.open_cells();
                let roomy = open
                    .iter()
                    .filter(|&&(x, y)| (-1..=1).all(|dy| (-1..=1).all(|dx| !maze.is_wall(x as i32 + dx, y as i32 + dy))))
                    .count();
                // A fully open 3x3 around a cell only happens inside a room.
                assert!(roomy * 6 >= open.len(), "{size:?} seed {seed}: {roomy} room cells of {}", open.len());
            }
        }
    }

    #[test]
    fn arenas_are_full_of_loops_and_nearly_free_of_dead_ends() {
        let level3 = crate::maze::generate(3);
        for size in ALL_ARENA_SIZES {
            for seed in SEEDS {
                let maze = generate_arena(size, seed);
                let open = maze.open_cells();
                assert!(maze.dead_ends() * 10 <= level3.dead_ends(), "{size:?} seed {seed}: {} dead ends", maze.dead_ends());
                // Junctions: where a fight can go more than one way.
                let junctions = open.iter().filter(|&&(x, y)| neighbours_open(&maze, x as i32, y as i32) >= 3).count();
                assert!(junctions * 3 >= open.len(), "{size:?} seed {seed}: {junctions} junctions");
                // Loops everywhere: no single cell whose loss would split the
                // map, so every corridor and every doorway has a way around.
                assert_eq!(cut_cells(&maze), 0, "{size:?} seed {seed} has a chokepoint");
            }
        }
    }

    #[test]
    fn arena_maps_place_everything_fairly_and_validly() {
        for size in ALL_ARENA_SIZES {
            for seed in SEEDS {
                let map = arena_map(size, seed, Theme::Facility);
                map.validate().unwrap();
                assert!(map.spawns.len() >= 6, "{size:?} seed {seed}");
                let kinds: Vec<PickupKind> = map.pickups.iter().map(|p| p.kind).collect();
                for needed in [
                    PickupKind::MegaHealth,
                    PickupKind::Weapon(Weapon::Rocket),
                    PickupKind::Weapon(Weapon::Railgun),
                    PickupKind::Armor,
                    PickupKind::Health,
                ] {
                    assert!(kinds.contains(&needed), "{size:?} seed {seed} lacks {needed:?}");
                }
                let mut cells: Vec<(u32, u32)> = map.pickups.iter().map(|p| p.cell).collect();
                cells.extend(map.spawns.iter().map(|&(x, y)| (x as u32, y as u32)));
                let total = cells.len();
                cells.sort_unstable();
                cells.dedup();
                assert_eq!(cells.len(), total, "{size:?} seed {seed} stacked two things");
                // Every kind appears as often on one side as the other: the
                // counts of each kind are twin-closed.
                let plan = Plan::build(size, seed);
                for p in &map.pickups {
                    let twin = plan.twin_cell((p.cell.0 as i32, p.cell.1 as i32));
                    assert!(
                        map.pickups.iter().any(|q| q.kind == p.kind && q.cell == (twin.0 as u32, twin.1 as u32)),
                        "{size:?} seed {seed}: {:?} has no twin",
                        p.kind
                    );
                }
                // Power weapons and the mega sit in open ground, not corridors.
                for p in map.pickups.iter().filter(|p| {
                    matches!(p.kind, PickupKind::MegaHealth | PickupKind::Weapon(Weapon::Rocket | Weapon::Railgun))
                }) {
                    assert!(plan.room_at((p.cell.0 as i32, p.cell.1 as i32)).is_some(), "{size:?} seed {seed}: {:?} in a corridor", p.kind);
                }
            }
        }
    }

    #[test]
    fn size_codes_round_trip() {
        for size in ALL_ARENA_SIZES {
            assert_eq!(ArenaSize::from_code(size.code()), Some(size));
        }
        assert_eq!(ArenaSize::from_code("huge"), None);
    }
}
