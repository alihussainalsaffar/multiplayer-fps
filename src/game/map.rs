//! A playable map: the maze grid plus everything placed on it.
//!
//! The grid decides where you can walk; the map adds the visual theme, where
//! players spawn, where pickups lie and what props dress the rooms. Hand-made
//! maps list all of that; generated ones get it placed automatically, spread
//! out so no corner of the map is empty and no two spawns sit on top of each
//! other.

use super::rng::Rng;
use super::weapons::Weapon;
use crate::maze::Maze;

/// The look of a level. Purely visual: the rules are the same in every theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Theme {
    /// The generated stone look, with no downloaded textures needed.
    Classic,
    Facility,
    Dungeon,
    Neon,
}

pub const ALL_THEMES: [Theme; 4] = [Theme::Classic, Theme::Facility, Theme::Dungeon, Theme::Neon];

impl Theme {
    pub fn code(self) -> &'static str {
        match self {
            Theme::Classic => "classic",
            Theme::Facility => "facility",
            Theme::Dungeon => "dungeon",
            Theme::Neon => "neon",
        }
    }

    pub fn from_code(code: &str) -> Option<Theme> {
        ALL_THEMES.iter().copied().find(|t| t.code() == code)
    }

    /// The default look for each generated level, so the three difficulties
    /// also look different from each other.
    pub fn for_level(level: u32) -> Theme {
        match level {
            1 => Theme::Facility,
            2 => Theme::Dungeon,
            _ => Theme::Neon,
        }
    }

    /// The prop models this theme ships, as named in
    /// `assets/models/props/<theme>/<name>.obj`. Classic has none.
    pub fn prop_names(self) -> &'static [&'static str] {
        match self {
            Theme::Classic => &[],
            Theme::Facility => &["barrel", "tank", "crate", "terminal", "generator", "pipe"],
            Theme::Dungeon => &["barrel", "crate", "pillar", "rubble", "brazier", "lantern"],
            Theme::Neon => &["pylon", "pillar", "cube", "antenna", "beacon"],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PickupKind {
    /// +25 health, up to the normal maximum.
    Health,
    /// +50 health, allowed past the maximum up to the overheal cap.
    MegaHealth,
    /// +50 armour.
    Armor,
    /// Tops up every weapon the player carries.
    Ammo,
    /// Gives the weapon, or ammo for it if the player already has it.
    Weapon(Weapon),
}

impl PickupKind {
    pub fn code(self) -> &'static str {
        match self {
            PickupKind::Health => "health",
            PickupKind::MegaHealth => "mega",
            PickupKind::Armor => "armor",
            PickupKind::Ammo => "ammo",
            PickupKind::Weapon(weapon) => weapon.code(),
        }
    }

    pub fn from_code(code: &str) -> Option<PickupKind> {
        match code {
            "health" => Some(PickupKind::Health),
            "mega" => Some(PickupKind::MegaHealth),
            "armor" => Some(PickupKind::Armor),
            "ammo" => Some(PickupKind::Ammo),
            other => Weapon::from_code(other).map(PickupKind::Weapon),
        }
    }

    /// Seconds before a taken pickup comes back. The strong ones take longer,
    /// so controlling them is worth something.
    pub fn respawn_time(self) -> f32 {
        match self {
            PickupKind::Health => 15.0,
            PickupKind::Ammo => 15.0,
            PickupKind::Armor => 25.0,
            PickupKind::MegaHealth => 35.0,
            PickupKind::Weapon(Weapon::Railgun) | PickupKind::Weapon(Weapon::Rocket) => 30.0,
            PickupKind::Weapon(_) => 20.0,
        }
    }
}

/// A pickup location, always the centre of an open cell.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PickupSpot {
    pub kind: PickupKind,
    pub cell: (u32, u32),
}

impl PickupSpot {
    pub fn position(&self) -> (f32, f32) {
        (self.cell.0 as f32 + 0.5, self.cell.1 as f32 + 0.5)
    }
}

/// Decoration: the name of a prop model in the level's theme, where it
/// stands and which way it faces. Props do not block movement; they sit
/// against walls or in corners where nobody walks.
#[derive(Debug, Clone, PartialEq)]
pub struct Prop {
    pub kind: String,
    pub x: f32,
    pub y: f32,
    pub yaw: f32,
}

#[derive(Debug, Clone)]
pub struct Map {
    pub name: String,
    pub maze: Maze,
    pub theme: Theme,
    /// Cell centres players may spawn on. Server-side only: clients never
    /// need to know them.
    pub spawns: Vec<(f32, f32)>,
    pub pickups: Vec<PickupSpot>,
    pub props: Vec<Prop>,
}

impl Map {
    /// Wrap a bare grid, placing spawns and pickups automatically.
    pub fn from_maze(name: &str, maze: Maze, theme: Theme) -> Map {
        let mut map = Map {
            name: name.to_string(),
            maze,
            theme,
            spawns: Vec::new(),
            pickups: Vec::new(),
            props: Vec::new(),
        };
        map.place_spawns();
        map.place_pickups();
        map
    }

    /// A generated level: grid, theme, placement and props. The grid is
    /// exactly `maze::generate(level)`: the graded levels never change.
    pub fn generated(level: u32) -> Map {
        let mut map = Map::from_maze(
            &format!("Level {level}"),
            crate::maze::generate(level),
            Theme::for_level(level),
        );
        map.decorate(0xDEC0_0000 + level as u64);
        map
    }

    /// Replace spawns and pickups with automatic ones, as `from_maze` places
    /// them. Props left standing on a new spawn or pickup cell are removed.
    pub fn auto_place(&mut self) {
        self.place_spawns();
        self.place_pickups();
        let taken = self.occupied_cells();
        self.props.retain(|p| !taken.contains(&(p.x.floor() as i32, p.y.floor() as i32)));
    }

    /// Cells holding a spawn or a pickup.
    fn occupied_cells(&self) -> Vec<(i32, i32)> {
        let mut cells: Vec<(i32, i32)> = self
            .spawns
            .iter()
            .map(|&(x, y)| (x.floor() as i32, y.floor() as i32))
            .collect();
        cells.extend(self.pickups.iter().map(|p| (p.cell.0 as i32, p.cell.1 as i32)));
        cells
    }

    fn open_cells(&self) -> Vec<(u32, u32)> {
        self.maze
            .open_cells()
            .into_iter()
            .map(|(x, y)| (x as u32, y as u32))
            .collect()
    }

    fn place_spawns(&mut self) {
        let open = self.open_cells();
        let count = (open.len() / 12).clamp(6, 16);
        self.spawns = spread_out(&open, &[], count)
            .into_iter()
            .map(|(x, y)| (x as f32 + 0.5, y as f32 + 0.5))
            .collect();
    }

    fn place_pickups(&mut self) {
        let open = self.open_cells();
        let taken: Vec<(u32, u32)> = self
            .spawns
            .iter()
            .map(|&(x, y)| (x.floor() as u32, y.floor() as u32))
            .collect();

        // Power weapons and mega health first, so they get the most spread-out
        // spots; the common pickups fill in around them.
        let mut wanted = vec![
            PickupKind::Weapon(Weapon::Rocket),
            PickupKind::Weapon(Weapon::Railgun),
            PickupKind::MegaHealth,
            PickupKind::Weapon(Weapon::Shotgun),
            PickupKind::Weapon(Weapon::Smg),
            PickupKind::Armor,
        ];
        let health = (open.len() / 30).clamp(2, 6);
        let ammo = (open.len() / 40).clamp(2, 5);
        wanted.extend(std::iter::repeat_n(PickupKind::Health, health));
        wanted.extend(std::iter::repeat_n(PickupKind::Ammo, ammo));
        if open.len() > 200 {
            wanted.push(PickupKind::Armor);
        }

        let cells = spread_out(&open, &taken, wanted.len());
        self.pickups = wanted
            .into_iter()
            .zip(cells)
            .map(|(kind, cell)| PickupSpot { kind, cell })
            .collect();
    }

    /// Everything a client needs, as one space-free token per field:
    /// `name theme grid pickups props`.
    pub fn encode(&self) -> String {
        let pickups = join_or_dash(
            self.pickups
                .iter()
                .map(|p| format!("{}:{}:{}", p.kind.code(), p.cell.0, p.cell.1)),
        );
        let props = join_or_dash(self.props.iter().map(|p| {
            format!("{}:{:.2}:{:.2}:{:.3}", escape(&p.kind), p.x, p.y, p.yaw)
        }));
        format!(
            "{} {} {} {} {}",
            escape(&self.name),
            self.theme.code(),
            self.maze.encode(),
            pickups,
            props
        )
    }

    /// Inverse of `encode`. Spawns are not sent, so they come back empty.
    pub fn decode(data: &str) -> Option<Map> {
        let mut fields = data.split(' ');
        let name = unescape(fields.next()?)?;
        let theme = Theme::from_code(fields.next()?)?;
        let maze = Maze::decode(fields.next()?)?;
        let pickups = split_dash(fields.next()?)
            .map(|entry| {
                let mut f = entry.split(':');
                let kind = PickupKind::from_code(f.next()?)?;
                let cell = (f.next()?.parse().ok()?, f.next()?.parse().ok()?);
                Some(PickupSpot { kind, cell })
            })
            .collect::<Option<Vec<_>>>()?;
        let props = split_dash(fields.next()?)
            .map(|entry| {
                let mut f = entry.split(':');
                Some(Prop {
                    kind: unescape(f.next()?)?,
                    x: f.next()?.parse().ok()?,
                    y: f.next()?.parse().ok()?,
                    yaw: f.next()?.parse().ok()?,
                })
            })
            .collect::<Option<Vec<_>>>()?;
        if fields.next().is_some() {
            return None;
        }
        Some(Map {
            name,
            maze,
            theme,
            spawns: Vec::new(),
            pickups,
            props,
        })
    }

    /// Anything wrong that would break a match on this map.
    pub fn validate(&self) -> Result<(), String> {
        if self.maze.open_cells().is_empty() {
            return Err("the maze has no open cell".into());
        }
        if !self.maze.is_connected() {
            return Err("some open areas cannot be reached".into());
        }
        let open = |x: f32, y: f32| !self.maze.is_wall(x.floor() as i32, y.floor() as i32);
        if let Some(&(x, y)) = self.spawns.iter().find(|&&(x, y)| !open(x, y)) {
            return Err(format!("the spawn at {x} {y} is inside a wall"));
        }
        if let Some(p) = self
            .pickups
            .iter()
            .find(|p| !open(p.position().0, p.position().1))
        {
            return Err(format!(
                "the {} pickup at {} {} is inside a wall",
                p.kind.code(),
                p.cell.0,
                p.cell.1
            ));
        }
        if let Some(p) = self.props.iter().find(|p| !open(p.x, p.y)) {
            return Err(format!("the {} prop at {} {} is inside a wall", p.kind, p.x, p.y));
        }
        Ok(())
    }

    /// The map file: grid rows first (exactly what `Maze::save_to_file`
    /// writes, so old `.maze` files still load), then optional `@` lines.
    ///
    /// ```text
    /// @name Arena
    /// @theme dungeon
    /// @spawn 3 5
    /// @pickup rocket 8 8
    /// @prop crate 4.5 6.5 0
    /// ```
    ///
    /// With no `@spawn` or `@pickup` lines they are placed automatically.
    pub fn parse_file(text: &str, default_name: &str) -> Result<Map, String> {
        let mut rows = Vec::new();
        let mut name = default_name.to_string();
        let mut theme = Theme::Classic;
        let mut spawns = Vec::new();
        let mut pickups = Vec::new();
        let mut props = Vec::new();

        for (number, raw) in text.lines().enumerate() {
            let line = raw.trim_end();
            let at = |what: &str| format!("line {}: {what}", number + 1);
            if line.is_empty() {
                continue;
            }
            let Some(directive) = line.strip_prefix('@') else {
                rows.push(line);
                continue;
            };
            let mut words = directive.split_whitespace();
            match words.next() {
                Some("name") => name = words.collect::<Vec<_>>().join(" "),
                Some("theme") => {
                    let code = words.next().unwrap_or("");
                    theme = Theme::from_code(code).ok_or_else(|| at(&format!("unknown theme '{code}'")))?;
                }
                Some("spawn") => {
                    let x: f32 = parse_word(words.next(), &at)?;
                    let y: f32 = parse_word(words.next(), &at)?;
                    spawns.push((x.floor() + 0.5, y.floor() + 0.5));
                }
                Some("pickup") => {
                    let code = words.next().unwrap_or("");
                    let kind = PickupKind::from_code(code)
                        .ok_or_else(|| at(&format!("unknown pickup '{code}'")))?;
                    let x: u32 = parse_word(words.next(), &at)?;
                    let y: u32 = parse_word(words.next(), &at)?;
                    pickups.push(PickupSpot { kind, cell: (x, y) });
                }
                Some("prop") => {
                    let kind = words.next().ok_or_else(|| at("a prop needs a name"))?.to_string();
                    props.push(Prop {
                        kind,
                        x: parse_word(words.next(), &at)?,
                        y: parse_word(words.next(), &at)?,
                        yaw: words.next().map_or(Ok(0.0), |w| parse_word(Some(w), &at))?,
                    });
                }
                Some(other) => return Err(at(&format!("unknown directive '@{other}'"))),
                None => return Err(at("an empty '@' line")),
            }
        }

        if rows.is_empty() {
            return Err("the file has no grid".into());
        }
        let maze = Maze::decode(&rows.join("|")).ok_or("grid rows must all have the same length")?;
        let mut map = Map {
            name,
            maze,
            theme,
            spawns,
            pickups,
            props,
        };
        if map.spawns.is_empty() {
            map.place_spawns();
        }
        if map.pickups.is_empty() {
            map.place_pickups();
        }
        map.validate()?;
        Ok(map)
    }

    pub fn load_from_file(path: &str) -> Result<Map, String> {
        let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
        let stem = std::path::Path::new(path)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("custom");
        Map::parse_file(&text, stem).map_err(|e| format!("{path}: {e}"))
    }

    /// Write the file format `parse_file` reads.
    pub fn to_file_text(&self) -> String {
        let mut out = self.maze.encode().replace('|', "\n");
        out.push('\n');
        out.push_str(&format!("@name {}\n@theme {}\n", self.name, self.theme.code()));
        for &(x, y) in &self.spawns {
            out.push_str(&format!("@spawn {} {}\n", x.floor(), y.floor()));
        }
        for p in &self.pickups {
            out.push_str(&format!("@pickup {} {} {}\n", p.kind.code(), p.cell.0, p.cell.1));
        }
        for p in &self.props {
            out.push_str(&format!("@prop {} {} {} {}\n", p.kind, p.x, p.y, p.yaw));
        }
        out
    }

    pub fn save_to_file(&self, path: &str) -> Result<(), String> {
        self.validate()?;
        std::fs::write(path, self.to_file_text()).map_err(|e| format!("{path}: {e}"))
    }
}

// ---------------------------------------------------------------------------
// Decoration
//
// Props are decoration only: they block neither movement nor shots, because
// the collision grid is the maze. So they must stand where nobody walks:
// tight against walls, in room corners, beside doorways, at the far end of a
// dead end. Never in a one-wide corridor, never on a spawn or a pickup,
// never in the middle of a room.
// ---------------------------------------------------------------------------

/// How a prop turns against its wall. `Prop::yaw` is the map-plane angle its
/// front (model +Z) faces, measured like a player's yaw: the front points
/// along `(cos yaw, sin yaw)` in map `(x, y)`.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Facing {
    /// Front into the room: screens, consoles.
    Out,
    /// Long side along the wall.
    Along,
    /// Square footprint: square to the wall, give or take a little.
    Square,
    /// Round: any angle.
    Any,
}

/// Distance from the wall face to the prop's centre, and how it turns. The
/// inset is the model's half-depth (see `assets/models/MANIFEST.md`), capped
/// at 0.25 so the prop always reads as standing against the wall; a fat one
/// sinks a hair into the wall rather than floating off it.
fn prop_fit(theme: Theme, kind: &str) -> (f32, Facing) {
    match (theme, kind) {
        (Theme::Facility, "terminal") => (0.18, Facing::Out),
        (Theme::Facility, "generator") => (0.21, Facing::Out),
        (Theme::Facility, "crate") => (0.25, Facing::Along),
        (Theme::Facility, "pipe") => (0.2, Facing::Square),
        (Theme::Dungeon, "crate") => (0.25, Facing::Square),
        (Theme::Dungeon, "pillar") => (0.12, Facing::Any),
        (Theme::Dungeon, "brazier") => (0.21, Facing::Any),
        (Theme::Dungeon, "lantern") => (0.14, Facing::Any),
        (Theme::Neon, "pylon" | "pillar") => (0.12, Facing::Any),
        (Theme::Neon, "cube") => (0.25, Facing::Square),
        (Theme::Neon, "antenna") => (0.25, Facing::Out),
        (Theme::Neon, "beacon") => (0.2, Facing::Any),
        _ => (0.25, Facing::Any),
    }
}

/// Which props go where in a theme. Repeats weight the pick.
struct Dressing {
    corner: &'static [&'static str],
    side: &'static [&'static str],
    /// One in a corner and one on the wall beside it.
    cluster: &'static [(&'static str, &'static str)],
    /// A matching pair on both sides of a doorway.
    flank: &'static [&'static str],
    /// Maze dead ends and corridor bends.
    corridor: &'static [&'static str],
}

fn dressing(theme: Theme) -> Option<Dressing> {
    match theme {
        Theme::Classic => None,
        Theme::Facility => Some(Dressing {
            corner: &["tank", "pipe", "tank", "barrel"],
            side: &["terminal", "terminal", "generator", "crate"],
            cluster: &[("tank", "barrel"), ("barrel", "crate"), ("pipe", "generator")],
            flank: &[],
            corridor: &["barrel", "pipe", "tank"],
        }),
        Theme::Dungeon => Some(Dressing {
            corner: &["pillar", "pillar", "barrel", "rubble"],
            side: &["brazier", "lantern", "lantern", "crate"],
            cluster: &[("barrel", "crate"), ("crate", "barrel"), ("barrel", "barrel")],
            flank: &["brazier"],
            corridor: &["lantern", "barrel", "lantern", "rubble"],
        }),
        Theme::Neon => Some(Dressing {
            corner: &["beacon", "pylon", "cube"],
            side: &["cube", "antenna", "beacon"],
            cluster: &[("cube", "cube"), ("beacon", "cube")],
            flank: &["pylon", "pillar"],
            corridor: &["beacon", "pylon"],
        }),
    }
}

const ORTHOGONAL: [(i32, i32); 4] = [(1, 0), (0, 1), (-1, 0), (0, -1)];

/// Snap to what the wire keeps (`Map::encode` writes 2 and 3 decimals), so a
/// decorated map comes back from the wire bit for bit.
fn quantize(value: f32, scale: f32) -> f32 {
    (value * scale).round() / scale
}

/// Stand `kind` in `cell`, pushed against the walls in `walls` (directions
/// from the cell to each wall). `slide` moves it along a single wall, `spin`
/// in 0..1 picks its angle where the prop allows a choice.
fn stand(theme: Theme, kind: &str, cell: (i32, i32), walls: &[(i32, i32)], slide: f32, spin: f32) -> Prop {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let (inset, facing) = prop_fit(theme, kind);
    let (mut x, mut y) = (cell.0 as f32 + 0.5, cell.1 as f32 + 0.5);
    let (mut away_x, mut away_y) = (0.0f32, 0.0f32);
    for &(dx, dy) in walls {
        if dx != 0 {
            x = cell.0 as f32 + if dx < 0 { inset } else { 1.0 - inset };
        }
        if dy != 0 {
            y = cell.1 as f32 + if dy < 0 { inset } else { 1.0 - inset };
        }
        away_x -= dx as f32;
        away_y -= dy as f32;
    }
    if let [(dx, _)] = walls {
        if *dx != 0 {
            y += slide;
        } else {
            x += slide;
        }
    }
    let out = away_y.atan2(away_x);
    let yaw = match facing {
        Facing::Out => out,
        Facing::Along => out + if spin < 0.5 { FRAC_PI_2 } else { -FRAC_PI_2 },
        Facing::Square => out + (spin * 4.0).floor() * FRAC_PI_2 + ((spin * 4.0).fract() - 0.5) * 0.3,
        Facing::Any => spin * TAU,
    };
    Prop {
        kind: kind.to_string(),
        x: quantize(x, 100.0),
        y: quantize(y, 100.0),
        yaw: quantize(yaw.rem_euclid(TAU), 1000.0),
    }
}

/// What the decorator knows about the grid.
struct Survey<'a> {
    maze: &'a Maze,
    width: i32,
    height: i32,
    /// Free-standing wall pieces (pillars, short cover walls): they count as
    /// open ground when finding rooms, and props never lean on them.
    cover: Vec<bool>,
    /// Open cells that belong to a room: inside some 3x3 block of open
    /// ground (cover allowed). One- and two-wide corridors never qualify.
    room: Vec<bool>,
}

impl<'a> Survey<'a> {
    fn of(maze: &'a Maze) -> Survey<'a> {
        let (width, height) = (maze.width as i32, maze.height as i32);
        let at = |x: i32, y: i32| (y * width + x) as usize;
        let mut cover = vec![false; (width * height) as usize];
        let mut seen = vec![false; cover.len()];
        for start in 0..cover.len() {
            let (sx, sy) = (start as i32 % width, start as i32 / width);
            if seen[start] || !maze.is_wall(sx, sy) {
                continue;
            }
            // Flood one wall piece; small and away from the border is cover.
            seen[start] = true;
            let mut piece = vec![(sx, sy)];
            let mut i = 0;
            let mut touches_border = false;
            while i < piece.len() {
                let (x, y) = piece[i];
                i += 1;
                touches_border |= x == 0 || y == 0 || x == width - 1 || y == height - 1;
                for (dx, dy) in ORTHOGONAL {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx >= 0 && ny >= 0 && nx < width && ny < height && maze.is_wall(nx, ny) && !seen[at(nx, ny)] {
                        seen[at(nx, ny)] = true;
                        piece.push((nx, ny));
                    }
                }
            }
            if !touches_border && piece.len() <= 4 {
                for (x, y) in piece {
                    cover[at(x, y)] = true;
                }
            }
        }

        let mut room = vec![false; cover.len()];
        let clear = |x: i32, y: i32| x >= 0 && y >= 0 && x < width && y < height && (!maze.is_wall(x, y) || cover[at(x, y)]);
        for cy in 1..height - 1 {
            for cx in 1..width - 1 {
                if (-1..=1).all(|dy| (-1..=1).all(|dx| clear(cx + dx, cy + dy))) {
                    for dy in -1..=1 {
                        for dx in -1..=1 {
                            if !maze.is_wall(cx + dx, cy + dy) {
                                room[at(cx + dx, cy + dy)] = true;
                            }
                        }
                    }
                }
            }
        }
        Survey {
            maze,
            width,
            height,
            cover,
            room,
        }
    }

    fn index(&self, (x, y): (i32, i32)) -> usize {
        (y * self.width + x) as usize
    }

    fn open(&self, (x, y): (i32, i32)) -> bool {
        !self.maze.is_wall(x, y)
    }

    fn in_room(&self, cell: (i32, i32)) -> bool {
        self.open(cell) && self.room[self.index(cell)]
    }

    /// A wall a prop can lean on: real wall, not a pillar.
    fn solid(&self, (x, y): (i32, i32)) -> bool {
        let inside = x >= 0 && y >= 0 && x < self.width && y < self.height;
        self.maze.is_wall(x, y) && !(inside && self.cover[self.index((x, y))])
    }

    fn solid_dirs(&self, (x, y): (i32, i32)) -> Vec<(i32, i32)> {
        ORTHOGONAL.iter().copied().filter(|&(dx, dy)| self.solid((x + dx, y + dy))).collect()
    }

    /// Walled on two opposite sides and open on the other two: a one-wide
    /// corridor that people run through.
    fn walkway(&self, (x, y): (i32, i32)) -> bool {
        let wall = |dx: i32, dy: i32| self.maze.is_wall(x + dx, y + dy);
        (!wall(-1, 0) && !wall(1, 0) && wall(0, -1) && wall(0, 1)) || (!wall(0, -1) && !wall(0, 1) && wall(-1, 0) && wall(1, 0))
    }

    /// A room cell next to an opening out of the room: people come through
    /// here.
    fn doorway(&self, (x, y): (i32, i32)) -> bool {
        self.in_room((x, y))
            && ORTHOGONAL
                .iter()
                .any(|&(dx, dy)| self.open((x + dx, y + dy)) && !self.in_room((x + dx, y + dy)))
    }

    /// Connected rooms, in scan order so decoration is deterministic.
    fn regions(&self) -> Vec<Vec<(i32, i32)>> {
        let mut seen = vec![false; self.room.len()];
        let mut regions = Vec::new();
        for y in 0..self.height {
            for x in 0..self.width {
                if !self.in_room((x, y)) || seen[self.index((x, y))] {
                    continue;
                }
                seen[self.index((x, y))] = true;
                let mut cells = vec![(x, y)];
                let mut i = 0;
                while i < cells.len() {
                    let (cx, cy) = cells[i];
                    i += 1;
                    for (dx, dy) in ORTHOGONAL {
                        let next = (cx + dx, cy + dy);
                        if self.in_room(next) && !seen[self.index(next)] {
                            seen[self.index(next)] = true;
                            cells.push(next);
                        }
                    }
                }
                regions.push(cells);
            }
        }
        regions
    }
}

fn pick<'a>(rng: &mut Rng, list: &[&'a str]) -> &'a str {
    list[rng.below(list.len())]
}

fn shuffle<T>(rng: &mut Rng, items: &mut [T]) {
    for i in (1..items.len()).rev() {
        items.swap(i, rng.below(i + 1));
    }
}

fn perpendicular(a: (i32, i32), b: (i32, i32)) -> bool {
    a.0 * b.0 + a.1 * b.1 == 0
}

impl Map {
    /// Dress the rooms with the theme's props, replacing any props already
    /// there. Deterministic in `seed`. Classic gets none.
    ///
    /// A few props per room, more in big rooms, pushed into corners and
    /// against walls; mazes without rooms get a few in dead ends and at
    /// corridor bends.
    pub fn decorate(&mut self, seed: u64) {
        self.props.clear();
        let Some(dressing) = dressing(self.theme) else {
            return;
        };
        let theme = self.theme;
        let mut rng = Rng::new(seed ^ 0xDEC0_DEC0_DEC0_DEC0);
        let survey = Survey::of(&self.maze);
        let taken = self.occupied_cells();
        let free = |cell: (i32, i32)| survey.open(cell) && !taken.contains(&cell) && !survey.walkway(cell);
        let mut props: Vec<Prop> = Vec::new();
        let clear_of = |props: &[Prop], p: &Prop, gap: f32| {
            props
                .iter()
                .all(|q| (q.x - p.x).powi(2) + (q.y - p.y).powi(2) >= gap * gap)
        };

        for region in survey.regions() {
            let usable: Vec<(i32, i32)> = region
                .iter()
                .copied()
                .filter(|&c| free(c) && !survey.doorway(c))
                .collect();
            let mut corners: Vec<(i32, i32)> = usable
                .iter()
                .copied()
                .filter(|&c| {
                    let d = survey.solid_dirs(c);
                    d.len() == 2 && perpendicular(d[0], d[1])
                })
                .collect();
            let mut sides: Vec<(i32, i32)> = usable
                .iter()
                .copied()
                .filter(|&c| survey.solid_dirs(c).len() == 1)
                .collect();
            shuffle(&mut rng, &mut corners);
            shuffle(&mut rng, &mut sides);
            let budget = (region.len() / 8).clamp(1, 6);
            let mut placed = 0;

            // A doorway framed by a matching pair, once per room.
            let flanked = theme == Theme::Neon || rng.below(2) == 0;
            if !dressing.flank.is_empty() && region.len() >= 16 && flanked {
                if let Some((a, b, wall)) = find_flanks(&survey, &sides) {
                    let kind = pick(&mut rng, dressing.flank);
                    let spin = rng.next_f32();
                    let pair = [
                        stand(theme, kind, a, &[wall], 0.0, spin),
                        stand(theme, kind, b, &[wall], 0.0, spin),
                    ];
                    if pair.iter().all(|p| clear_of(&props, p, 0.85)) {
                        props.extend(pair);
                        placed += 2;
                        sides.retain(|&c| c != a && c != b);
                    }
                }
            }

            let (mut corner_at, mut side_at) = (0, 0);
            while placed < budget && (corner_at < corners.len() || side_at < sides.len()) {
                // Alternate corners and walls, so a room is not all one or
                // the other.
                let use_corner = corner_at < corners.len() && (placed % 2 == 0 || side_at >= sides.len());
                if use_corner {
                    let cell = corners[corner_at];
                    corner_at += 1;
                    let walls = survey.solid_dirs(cell);
                    let partner = walls
                        .iter()
                        .map(|&(dx, dy)| (cell.0 - dx, cell.1 - dy))
                        .find(|n| sides.contains(n));
                    let cluster = rng.below(100) < 40 && budget - placed >= 2;
                    if let (Some(next), true) = (partner, cluster) {
                        let (a, b) = dressing.cluster[rng.below(dressing.cluster.len())];
                        let first = stand(theme, a, cell, &walls, 0.0, rng.next_f32());
                        let slide = rng.range(-0.1, 0.1);
                        let second = stand(theme, b, next, &survey.solid_dirs(next), slide, rng.next_f32());
                        if clear_of(&props, &first, 0.85) && clear_of(&props, &second, 0.85) {
                            props.push(first);
                            props.push(second);
                            placed += 2;
                            sides.retain(|&c| c != next);
                            continue;
                        }
                    }
                    let prop = stand(theme, pick(&mut rng, dressing.corner), cell, &walls, 0.0, rng.next_f32());
                    if clear_of(&props, &prop, 0.85) {
                        props.push(prop);
                        placed += 1;
                    }
                } else {
                    let cell = sides[side_at];
                    side_at += 1;
                    let slide = rng.range(-0.15, 0.15);
                    let walls = survey.solid_dirs(cell);
                    let prop = stand(theme, pick(&mut rng, dressing.side), cell, &walls, slide, rng.next_f32());
                    if clear_of(&props, &prop, 1.2) {
                        props.push(prop);
                        placed += 1;
                    }
                }
            }
        }

        // Corridors: dead ends first (nobody walks through them), then the
        // outer corner of bends. Kept sparse and away from room doors.
        let corridor: Vec<(i32, i32)> = self
            .maze
            .open_cells()
            .into_iter()
            .map(|(x, y)| (x as i32, y as i32))
            .filter(|&c| !survey.in_room(c))
            .collect();
        let near_room = |(x, y): (i32, i32)| (-1..=1).any(|dy| (-1..=1).any(|dx| survey.in_room((x + dx, y + dy))));
        let mut dead_ends = Vec::new();
        let mut bends = Vec::new();
        for &cell in &corridor {
            if !free(cell) || near_room(cell) {
                continue;
            }
            let walls: Vec<(i32, i32)> = ORTHOGONAL
                .iter()
                .copied()
                .filter(|&(dx, dy)| self.maze.is_wall(cell.0 + dx, cell.1 + dy))
                .collect();
            let solid = survey.solid_dirs(cell);
            if walls.len() == 3 {
                // Lean on the back wall, facing the way in.
                if let Some((ox, oy)) = ORTHOGONAL.iter().copied().find(|d| !walls.contains(d)) {
                    if solid.contains(&(-ox, -oy)) {
                        dead_ends.push((cell, vec![(-ox, -oy)]));
                    }
                }
            } else if walls.len() == 2 && solid.len() == 2 && perpendicular(walls[0], walls[1]) {
                bends.push((cell, solid));
            }
        }
        shuffle(&mut rng, &mut dead_ends);
        shuffle(&mut rng, &mut bends);
        let budget = if corridor.len() >= 12 { (corridor.len() / 30).max(1) } else { 0 };
        let mut spots: Vec<(i32, i32)> = Vec::new();
        for (cell, walls) in dead_ends.into_iter().chain(bends) {
            if spots.len() >= budget {
                break;
            }
            if spots.iter().any(|s| (s.0 - cell.0).abs() < 3 && (s.1 - cell.1).abs() < 3) {
                continue;
            }
            let prop = stand(theme, pick(&mut rng, dressing.corridor), cell, &walls, 0.0, rng.next_f32());
            if clear_of(&props, &prop, 1.5) {
                props.push(prop);
                spots.push(cell);
            }
        }
        self.props = props;
    }

    /// A prop of `kind` for the point (x, y), pushed against the nearest wall
    /// of that cell (into the corner when two walls are close) and turned
    /// the way `decorate` turns it. None inside a wall. For the editor.
    pub fn prop_against_wall(&self, kind: &str, x: f32, y: f32) -> Option<Prop> {
        let cell = (x.floor() as i32, y.floor() as i32);
        if self.maze.is_wall(cell.0, cell.1) {
            return None;
        }
        let (fx, fy) = (x - cell.0 as f32, y - cell.1 as f32);
        let distance = |(dx, dy): (i32, i32)| match (dx, dy) {
            (-1, _) => fx,
            (1, _) => 1.0 - fx,
            (_, -1) => fy,
            _ => 1.0 - fy,
        };
        let mut walls: Vec<(i32, i32)> = ORTHOGONAL
            .iter()
            .copied()
            .filter(|&(dx, dy)| self.maze.is_wall(cell.0 + dx, cell.1 + dy))
            .collect();
        walls.sort_by(|&a, &b| distance(a).total_cmp(&distance(b)));
        // A fixed spin per cell: the same click gives the same prop, and
        // neighbouring cells still differ.
        let spin = (cell.0 * 7 + cell.1 * 13).rem_euclid(17) as f32 / 17.0;
        let Some(&nearest) = walls.first() else {
            return Some(Prop {
                kind: kind.to_string(),
                x: quantize(x, 100.0),
                y: quantize(y, 100.0),
                yaw: 0.0,
            });
        };
        let mut chosen = vec![nearest];
        if let Some(&second) = walls.iter().find(|&&d| perpendicular(d, nearest)) {
            if distance(second) < 0.3 {
                chosen.push(second);
            }
        }
        let slide = if chosen.len() == 1 {
            let along = if nearest.0 != 0 { fy } else { fx };
            (along - 0.5).clamp(-0.3, 0.3)
        } else {
            0.0
        };
        Some(stand(self.theme, kind, cell, &chosen, slide, spin))
    }
}

/// A cell, or a direction from one cell to its neighbour.
type Cell = (i32, i32);

/// Two wall cells either side of one doorway, on the same wall: where a
/// matching pair of props frames the way in. Returns both and the wall.
fn find_flanks(survey: &Survey, sides: &[Cell]) -> Option<(Cell, Cell, Cell)> {
    for &a in sides {
        let walls = survey.solid_dirs(a);
        let &[wall] = walls.as_slice() else {
            continue;
        };
        let along = (wall.1.abs(), wall.0.abs());
        // Walk along the wall across the doorway (one to three cells wide).
        let mut cell = (a.0 + along.0, a.1 + along.1);
        let mut width = 0;
        while width < 3 && survey.doorway(cell) && survey.open((cell.0 + wall.0, cell.1 + wall.1)) {
            cell = (cell.0 + along.0, cell.1 + along.1);
            width += 1;
        }
        if width > 0 && sides.contains(&cell) && survey.solid_dirs(cell) == walls {
            return Some((a, cell, wall));
        }
    }
    None
}

/// Pick `count` cells from `candidates`, each as far as possible from every
/// cell already chosen or `avoid`ed (farthest-point sampling). Deterministic:
/// the same grid always gives the same placement.
fn spread_out(candidates: &[(u32, u32)], avoid: &[(u32, u32)], count: usize) -> Vec<(u32, u32)> {
    let dist2 = |a: (u32, u32), b: (u32, u32)| {
        let dx = a.0 as f32 - b.0 as f32;
        let dy = a.1 as f32 - b.1 as f32;
        dx * dx + dy * dy
    };
    let pool: Vec<(u32, u32)> = candidates
        .iter()
        .copied()
        .filter(|c| !avoid.contains(c))
        .collect();
    if pool.is_empty() {
        return Vec::new();
    }

    // Nearest distance from each candidate to anything already placed.
    let mut nearest: Vec<f32> = pool
        .iter()
        .map(|&c| avoid.iter().map(|&a| dist2(c, a)).fold(f32::MAX, f32::min))
        .collect();
    let mut chosen = Vec::new();

    // With nothing to avoid yet, start from the cell nearest the middle, so
    // the first pick is not an arbitrary corner.
    if avoid.is_empty() {
        let (sx, sy) = pool.iter().fold((0.0, 0.0), |(x, y), c| (x + c.0 as f32, y + c.1 as f32));
        let middle = (sx / pool.len() as f32, sy / pool.len() as f32);
        let first = (0..pool.len())
            .min_by(|&a, &b| {
                let da = (pool[a].0 as f32 - middle.0).powi(2) + (pool[a].1 as f32 - middle.1).powi(2);
                let db = (pool[b].0 as f32 - middle.0).powi(2) + (pool[b].1 as f32 - middle.1).powi(2);
                da.total_cmp(&db)
            })
            .unwrap_or(0);
        chosen.push(pool[first]);
        for (i, &c) in pool.iter().enumerate() {
            nearest[i] = nearest[i].min(dist2(c, pool[first]));
        }
    }

    while chosen.len() < count.min(pool.len()) {
        let pick = (0..pool.len())
            .filter(|&i| !chosen.contains(&pool[i]))
            .max_by(|&a, &b| nearest[a].total_cmp(&nearest[b]).then(b.cmp(&a)))
            .expect("the pool still has an unchosen cell");
        let cell = pool[pick];
        chosen.push(cell);
        for (i, &c) in pool.iter().enumerate() {
            nearest[i] = nearest[i].min(dist2(c, cell));
        }
    }
    chosen
}

fn parse_word<T: std::str::FromStr>(word: Option<&str>, at: &dyn Fn(&str) -> String) -> Result<T, String> {
    let word = word.ok_or_else(|| at("missing a number"))?;
    word.parse().map_err(|_| at(&format!("'{word}' is not a number")))
}

fn join_or_dash(items: impl Iterator<Item = String>) -> String {
    let joined: Vec<String> = items.collect();
    if joined.is_empty() {
        "-".to_string()
    } else {
        joined.join(";")
    }
}

fn split_dash(field: &str) -> impl Iterator<Item = &str> {
    field.split(';').filter(|e| !e.is_empty() && *e != "-")
}

/// Make free text safe as one protocol token: no spaces or separators.
/// Percent-encoding, so any text survives and stays readable in a capture.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            ' ' => out.push_str("%20"),
            '%' => out.push_str("%25"),
            ':' => out.push_str("%3A"),
            ';' => out.push_str("%3B"),
            '|' => out.push_str("%7C"),
            '\n' | '\r' | '\t' => out.push_str("%20"),
            c => out.push(c),
        }
    }
    if out.is_empty() {
        "%00".to_string()
    } else {
        out
    }
}

pub fn unescape(token: &str) -> Option<String> {
    if token == "%00" {
        return Some(String::new());
    }
    let bytes = token.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = token.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_levels_place_spread_out_spawns_and_every_pickup_on_open_ground() {
        for level in 1..=3 {
            let map = Map::generated(level);
            map.validate().unwrap();
            assert!(map.spawns.len() >= 6, "level {level}");
            assert!(map.pickups.len() >= 10, "level {level}");
            // No two things in the same cell.
            let mut cells: Vec<(u32, u32)> = map.pickups.iter().map(|p| p.cell).collect();
            cells.extend(map.spawns.iter().map(|&(x, y)| (x as u32, y as u32)));
            let total = cells.len();
            cells.sort_unstable();
            cells.dedup();
            assert_eq!(cells.len(), total, "level {level} stacked two things in one cell");
        }
    }

    #[test]
    fn placement_is_deterministic() {
        let a = Map::generated(2);
        let b = Map::generated(2);
        assert_eq!(a.spawns, b.spawns);
        assert_eq!(a.pickups, b.pickups);
    }

    #[test]
    fn spawns_are_far_apart() {
        let map = Map::generated(3);
        let mut closest = f32::MAX;
        for (i, a) in map.spawns.iter().enumerate() {
            for b in &map.spawns[i + 1..] {
                closest = closest.min(((a.0 - b.0).powi(2) + (a.1 - b.1).powi(2)).sqrt());
            }
        }
        assert!(closest >= 3.0, "two spawns only {closest} apart");
    }

    #[test]
    fn a_map_survives_the_wire() {
        let mut map = Map::generated(1);
        map.props.push(Prop {
            kind: "crate".into(),
            x: 1.5,
            y: 2.5,
            yaw: 0.75,
        });
        map.name = "My Map: v2; final".into();
        let back = Map::decode(&map.encode()).unwrap();
        assert_eq!(back.name, map.name);
        assert_eq!(back.theme, map.theme);
        assert_eq!(back.maze.encode(), map.maze.encode());
        assert_eq!(back.pickups, map.pickups);
        assert_eq!(back.props, map.props);
        assert!(back.spawns.is_empty(), "spawns are server-only");
        assert!(!map.encode().contains("  "));
    }

    #[test]
    fn a_legacy_maze_file_still_loads_and_gets_placement() {
        let text = "#####\n#...#\n#...#\n#...#\n#####\n";
        let map = Map::parse_file(text, "tiny").unwrap();
        assert_eq!(map.name, "tiny");
        assert_eq!(map.theme, Theme::Classic);
        assert!(!map.spawns.is_empty() && !map.pickups.is_empty());
    }

    #[test]
    fn directives_are_read_and_written_back() {
        let text = "#######\n#.....#\n#.....#\n#######\n\
                    @name Test Room\n@theme neon\n@spawn 1 1\n@spawn 5 2\n\
                    @pickup rocket 3 1\n@pickup mega 3 2\n@prop crate 1.5 2.5 1.57\n";
        let map = Map::parse_file(text, "ignored").unwrap();
        assert_eq!(map.name, "Test Room");
        assert_eq!(map.theme, Theme::Neon);
        assert_eq!(map.spawns, vec![(1.5, 1.5), (5.5, 2.5)]);
        assert_eq!(map.pickups.len(), 2);
        assert_eq!(map.pickups[0].kind, PickupKind::Weapon(Weapon::Rocket));
        assert_eq!(map.props[0].kind, "crate");

        let again = Map::parse_file(&map.to_file_text(), "x").unwrap();
        assert_eq!(again.spawns, map.spawns);
        assert_eq!(again.pickups, map.pickups);
        assert_eq!(again.props, map.props);
    }

    #[test]
    fn bad_files_say_what_is_wrong() {
        let wall_pickup = "#####\n#...#\n#####\n@pickup health 0 0\n";
        assert!(Map::parse_file(wall_pickup, "x").unwrap_err().contains("inside a wall"));
        let unknown = "#####\n#...#\n#####\n@weather rain\n";
        assert!(Map::parse_file(unknown, "x").unwrap_err().contains("line 4"));
        let split = "#####\n#.#.#\n#####\n";
        assert!(Map::parse_file(split, "x").unwrap_err().contains("cannot be reached"));
    }

    #[test]
    fn escaping_round_trips_anything() {
        for text in ["plain", "with space", "a:b;c|d%e", "", "ÄÖ ü"] {
            let token = escape(text);
            assert!(!token.contains(' ') && !token.contains(':') && !token.contains(';'));
            assert!(!token.is_empty());
            assert_eq!(unescape(&token).as_deref(), Some(text));
        }
        assert_eq!(unescape("%zz"), None);
    }

    /// Every map the decorator is tested on: the graded levels, arenas of
    /// every size in every theme, and the shipped hand-made maps.
    fn decorated_maps() -> Vec<Map> {
        let mut maps: Vec<Map> = (1..=3).map(Map::generated).collect();
        for size in crate::game::arena::ALL_ARENA_SIZES {
            for seed in 0..6 {
                for theme in [Theme::Facility, Theme::Dungeon, Theme::Neon] {
                    maps.push(crate::game::arena::arena_map(size, seed, theme));
                }
            }
        }
        for name in ["reactor", "crypt", "grid"] {
            let mut map = Map::load_from_file(&format!("mazes/{name}.map")).unwrap();
            map.decorate(9);
            maps.push(map);
        }
        maps
    }

    #[test]
    fn props_stand_against_walls_off_the_walkways_and_items() {
        for map in decorated_maps() {
            let taken = map.occupied_cells();
            for p in &map.props {
                let cell = (p.x.floor() as i32, p.y.floor() as i32);
                let at = format!("{}: {} at {} {}", map.name, p.kind, p.x, p.y);
                assert!(
                    map.theme.prop_names().contains(&p.kind.as_str()),
                    "{at}: not a {} prop",
                    map.theme.code()
                );
                assert!(!map.maze.is_wall(cell.0, cell.1), "{at}: inside a wall");
                assert!(!taken.contains(&cell), "{at}: on a spawn or pickup");
                let wall = |dx: i32, dy: i32| map.maze.is_wall(cell.0 + dx, cell.1 + dy);
                let walkway = (!wall(-1, 0) && !wall(1, 0) && wall(0, -1) && wall(0, 1))
                    || (!wall(0, -1) && !wall(0, 1) && wall(-1, 0) && wall(1, 0));
                assert!(!walkway, "{at}: in a one-wide walkway");
                // Distance from the centre of the prop to the nearest wall face.
                let (fx, fy) = (p.x - cell.0 as f32, p.y - cell.1 as f32);
                let face = [((-1, 0), fx), ((1, 0), 1.0 - fx), ((0, -1), fy), ((0, 1), 1.0 - fy)]
                    .into_iter()
                    .filter(|&((dx, dy), _)| wall(dx, dy))
                    .map(|(_, d)| d)
                    .fold(f32::MAX, f32::min);
                assert!(face <= 0.3, "{at}: {face} from the nearest wall");
            }
        }
    }

    #[test]
    fn rooms_get_a_few_props_and_big_maps_more() {
        use crate::game::arena::{arena_map, ArenaSize};
        let small = arena_map(ArenaSize::Small, 3, Theme::Dungeon);
        let large = arena_map(ArenaSize::Large, 3, Theme::Dungeon);
        assert!(small.props.len() >= 8, "{}", small.props.len());
        assert!(large.props.len() > small.props.len());
        // Tasteful: at most one prop per eight open cells.
        for map in [&small, &large] {
            assert!(map.props.len() * 8 <= map.maze.open_cells().len(), "{} props", map.props.len());
        }
    }

    #[test]
    fn decoration_is_deterministic_and_classic_gets_none() {
        let mut a = Map::generated(2);
        let b = Map::generated(2);
        assert!(!a.props.is_empty());
        assert_eq!(a.props, b.props);
        a.decorate(1);
        let first = a.props.clone();
        a.decorate(2);
        assert_ne!(a.props, first, "a different seed should dress differently");
        a.decorate(1);
        assert_eq!(a.props, first);

        a.theme = Theme::Classic;
        a.decorate(1);
        assert!(a.props.is_empty());
        let classic = crate::game::arena::arena_map(crate::game::arena::ArenaSize::Medium, 4, Theme::Classic);
        assert!(classic.props.is_empty());
    }

    #[test]
    fn the_graded_levels_keep_their_exact_grids() {
        for level in 1..=3 {
            let map = Map::generated(level);
            assert_eq!(map.maze, crate::maze::generate(level), "level {level}");
            assert_eq!(map.maze.encode(), crate::maze::generate(level).encode());
            assert!(!map.props.is_empty(), "level {level} should be dressed");
        }
    }

    #[test]
    fn every_shipped_map_loads_and_validates() {
        let mut checked = 0;
        for entry in std::fs::read_dir("mazes").unwrap() {
            let path = entry.unwrap().path();
            let ext = path.extension().and_then(|e| e.to_str());
            if !matches!(ext, Some("map" | "maze")) {
                continue;
            }
            let map = Map::load_from_file(path.to_str().unwrap()).unwrap();
            map.validate().unwrap();
            let names = map.theme.prop_names();
            assert!(
                map.props.iter().all(|p| names.contains(&p.kind.as_str())),
                "{}",
                path.display()
            );
            if ext == Some("map") {
                // Hand-made maps place everything deliberately.
                assert!(
                    map.spawns.len() >= 8 && map.pickups.len() >= 10 && !map.props.is_empty(),
                    "{}",
                    path.display()
                );
            }
            checked += 1;
        }
        assert!(checked >= 4, "only {checked} maps in mazes/");
    }

    #[test]
    fn the_hand_made_maps_are_fair() {
        // Each map turns onto itself by a half turn, and so does its
        // placement: every spawn and pickup has a twin.
        for name in ["reactor", "crypt", "grid"] {
            let map = Map::load_from_file(&format!("mazes/{name}.map")).unwrap();
            let n = map.maze.width as u32 - 1;
            let turn = |(x, y): (u32, u32)| (n - x, n - y);
            for (x, y) in map.maze.open_cells() {
                let (tx, ty) = turn((x as u32, y as u32));
                assert!(!map.maze.is_wall(tx as i32, ty as i32), "{name}: grid not symmetric at {x} {y}");
            }
            for p in &map.pickups {
                assert!(
                    map.pickups.iter().any(|q| q.kind == p.kind && q.cell == turn(p.cell)),
                    "{name}: the {} at {:?} has no twin",
                    p.kind.code(),
                    p.cell
                );
            }
            let spawns: Vec<(u32, u32)> = map.spawns.iter().map(|&(x, y)| (x as u32, y as u32)).collect();
            for &s in &spawns {
                assert!(spawns.contains(&turn(s)), "{name}: spawn {s:?} has no twin");
            }
        }
    }

    #[test]
    fn a_prop_placed_by_hand_snaps_to_the_nearest_wall() {
        let text = "#######\n#.....#\n#.....#\n#.....#\n#######\n@theme facility\n";
        let map = Map::parse_file(text, "room").unwrap();
        // Near the top wall of cell (3, 1): pushed against it, facing down.
        let p = map.prop_against_wall("terminal", 3.4, 1.2).unwrap();
        assert!((p.y - 1.18).abs() < 1e-4 && (p.x - 3.4).abs() < 0.01, "{p:?}");
        assert!((p.yaw - std::f32::consts::FRAC_PI_2).abs() < 1e-3, "{p:?}");
        // Near a corner: into the corner.
        let p = map.prop_against_wall("tank", 1.1, 1.1).unwrap();
        assert!((p.x - 1.25).abs() < 1e-4 && (p.y - 1.25).abs() < 1e-4, "{p:?}");
        assert!(map.prop_against_wall("tank", 0.5, 0.5).is_none());
    }

    #[test]
    fn auto_place_replaces_items_and_clears_props_under_them() {
        let reference = Map::generated(1);
        let mut map = reference.clone();
        map.spawns.clear();
        map.pickups.clear();
        let (x, y) = reference.spawns[0];
        map.props.push(Prop {
            kind: "barrel".into(),
            x,
            y,
            yaw: 0.0,
        });
        map.auto_place();
        assert_eq!(map.spawns, reference.spawns);
        assert_eq!(map.pickups, reference.pickups);
        assert!(map.props.iter().all(|p| (p.x, p.y) != (x, y)));
    }

    #[test]
    fn every_pickup_code_round_trips() {
        let mut kinds = vec![
            PickupKind::Health,
            PickupKind::MegaHealth,
            PickupKind::Armor,
            PickupKind::Ammo,
        ];
        kinds.extend(crate::game::weapons::ALL_WEAPONS.map(PickupKind::Weapon));
        for kind in kinds {
            assert_eq!(PickupKind::from_code(kind.code()), Some(kind));
            assert!(kind.respawn_time() > 0.0);
        }
    }
}
