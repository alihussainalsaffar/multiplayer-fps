//! Map editor (bonus: "custom maze editing functionality is available to
//! players"). Paint the grid, place spawns, pickups and props, pick a theme,
//! generate levels and arenas, watch live whether the map is playable and
//! save it as the map file the server loads.
//!
//! `cargo run --bin editor -- [file]` (the file defaults to mazes/custom.map;
//! old `.maze` files load too and get spawns and pickups placed for them)

use macroquad::prelude::*;

use mfps::game::arena::{arena_map, ALL_ARENA_SIZES};
use mfps::game::map::ALL_THEMES;
use mfps::game::weapons::{Weapon, ALL_WEAPONS};
use mfps::game::{Map, PickupKind, PickupSpot, Theme};
use mfps::maze::Maze;

const DEFAULT_PATH: &str = "mazes/custom.map";
/// The subject's levels are odd-sized; +/- keeps that parity by stepping by 2.
const SIZE_STEP: i32 = 2;
const MIN_SIZE: i32 = 7;
const MAX_SIZE: i32 = 41;

const PANEL_WIDTH: f32 = 330.0;
const STATUS_HEIGHT: f32 = 62.0;
const PADDING: f32 = 16.0;
/// A message is a reaction to a key press, not permanent state: it fades out.
const MESSAGE_SECONDS: f32 = 8.0;

const WALL_COLOR: Color = Color::new(0.62, 0.68, 0.80, 1.0);
const FLOOR_COLOR: Color = Color::new(0.10, 0.11, 0.14, 1.0);
const GRID_COLOR: Color = Color::new(1.0, 1.0, 1.0, 0.08);
const PANEL_COLOR: Color = Color::new(0.07, 0.08, 0.11, 1.0);
const KEY_COLOR: Color = Color::new(0.95, 0.84, 0.42, 1.0);
const SPAWN_COLOR: Color = Color::new(0.25, 0.85, 0.35, 1.0);
const PROP_COLOR: Color = Color::new(0.98, 0.78, 0.25, 1.0);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tool {
    /// Left paints floor, right paints wall.
    Paint,
    Spawn,
    Pickup,
    Prop,
    /// Removes spawns, pickups and props; never touches the grid.
    Erase,
}

/// Tools in the order Q cycles them, with the key that picks each.
const TOOLS: [(Tool, &str, KeyCode); 5] = [
    (Tool::Paint, "B", KeyCode::B),
    (Tool::Spawn, "N", KeyCode::N),
    (Tool::Pickup, "I", KeyCode::I),
    (Tool::Prop, "O", KeyCode::O),
    (Tool::Erase, "E", KeyCode::E),
];

impl Tool {
    fn name(self) -> &'static str {
        match self {
            Tool::Paint => "paint walls",
            Tool::Spawn => "spawns",
            Tool::Pickup => "pickups",
            Tool::Prop => "props",
            Tool::Erase => "erase items",
        }
    }

    fn next(self) -> Tool {
        let at = TOOLS.iter().position(|&(t, _, _)| t == self).unwrap_or(0);
        TOOLS[(at + 1) % TOOLS.len()].0
    }
}

/// Single source of truth for the help panel and the console listing
/// (the tool keys are listed from `TOOLS`).
const CONTROLS: &[(&str, &str)] = &[
    ("left / drag", "floor, or place item"),
    ("right / drag", "wall, or remove item"),
    ("Q", "next tool"),
    ("Tab / wheel", "next kind (Shift: back)"),
    ("T", "next theme"),
    ("A", "arena: small/medium/large"),
    ("G", "next level"),
    ("1 / 2 / 3", "generate that level"),
    ("D", "decorate with props"),
    ("P", "auto spawns + pickups"),
    ("C / F", "all wall / all floor"),
    ("+ / = / -", "grow / shrink by 2"),
    ("S, Ctrl+S", "save to the file"),
    ("L", "load / reload the file"),
    ("Escape", "quit"),
];

/// Every pickup the tool can place, in Tab order.
fn pickup_kinds() -> Vec<PickupKind> {
    let mut kinds = vec![
        PickupKind::Health,
        PickupKind::MegaHealth,
        PickupKind::Armor,
        PickupKind::Ammo,
    ];
    kinds.extend(ALL_WEAPONS.map(PickupKind::Weapon));
    kinds
}

/// Colour and two-letter label of a pickup on the grid and in the legend.
fn pickup_look(kind: PickupKind) -> (Color, &'static str) {
    match kind {
        PickupKind::Health => (Color::new(0.92, 0.32, 0.32, 1.0), "HP"),
        PickupKind::MegaHealth => (Color::new(0.90, 0.25, 0.90, 1.0), "MH"),
        PickupKind::Armor => (Color::new(0.30, 0.52, 1.00, 1.0), "AR"),
        PickupKind::Ammo => (Color::new(0.60, 0.78, 0.25, 1.0), "AM"),
        PickupKind::Weapon(Weapon::Pistol) => (Color::new(0.80, 0.80, 0.80, 1.0), "PI"),
        PickupKind::Weapon(Weapon::Smg) => (Color::new(1.00, 0.78, 0.25, 1.0), "SM"),
        PickupKind::Weapon(Weapon::Shotgun) => (Color::new(0.32, 0.86, 0.48, 1.0), "SG"),
        PickupKind::Weapon(Weapon::Railgun) => (Color::new(0.25, 0.90, 0.90, 1.0), "RG"),
        PickupKind::Weapon(Weapon::Rocket) => (Color::new(1.00, 0.48, 0.12, 1.0), "RL"),
    }
}

/// `index` moved by `delta` through a list of `len`, wrapping both ways.
fn cycle(index: usize, len: usize, delta: i32) -> usize {
    if len == 0 {
        return 0;
    }
    (index as i64 + delta as i64).rem_euclid(len as i64) as usize
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        print_controls();
        return;
    }
    let path = args
        .into_iter()
        .next()
        .unwrap_or_else(|| DEFAULT_PATH.to_string());
    print_controls();
    println!("editing {path}");

    // A fresh seed per session, so A gives new arenas every time; each one
    // is still reproducible from the seed shown in the message.
    let seed = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(1, |d| d.as_secs() % 100_000);

    // An existing file is edited, anything else starts from a generated level.
    let (map, message) = if std::path::Path::new(&path).exists() {
        match Map::load_from_file(&path) {
            Ok(map) => (map, Message::ok(format!("loaded {path}"))),
            Err(error) => (Map::generated(1), Message::error(error)),
        }
    } else {
        (
            Map::generated(1),
            Message::info(format!("{path} does not exist yet: starting from level 1")),
        )
    };
    let mut editor = Editor::new(path, map, seed);
    editor.message = Some(message);

    macroquad::Window::from_config(
        Conf {
            window_title: "maze wars - map editor".to_string(),
            window_width: 1240,
            window_height: 820,
            window_resizable: false,
            ..Default::default()
        },
        edit(editor),
    );
}

fn print_controls() {
    println!("map editor - usage: cargo run --bin editor -- [file]");
    println!("             the file defaults to {DEFAULT_PATH}; .maze files load too");
    println!("tools:");
    for &(tool, key, _) in &TOOLS {
        println!("  {key:<20}{}", tool.name());
    }
    println!("controls:");
    for &(key, action) in CONTROLS {
        println!("  {key:<20}{action}");
    }
    println!("pickups (Tab with the pickup tool):");
    let kinds: Vec<&str> = pickup_kinds().iter().map(|k| k.code()).collect();
    println!("  {}", kinds.join(", "));
    println!("a map is only saved when every open cell can be reached and every");
    println!("spawn, pickup and prop stands on open floor.");
}

struct Editor {
    path: String,
    map: Map,
    /// Last level handed to the generator, so `G` can cycle 1 -> 2 -> 3 -> 1.
    level: u32,
    /// Index into ALL_ARENA_SIZES of the last arena, so `A` cycles sizes.
    arena: usize,
    /// Next seed for an arena or a decoration; bumped on every use.
    seed: u64,
    tool: Tool,
    /// Index into `pickup_kinds()`.
    pickup: usize,
    /// Index into the theme's prop names.
    prop: usize,
    message: Option<Message>,
}

struct Message {
    text: String,
    color: Color,
    age: f32,
}

impl Message {
    fn ok(text: String) -> Message {
        Message::new(text, GREEN)
    }

    fn error(text: String) -> Message {
        Message::new(text, RED)
    }

    fn info(text: String) -> Message {
        Message::new(text, LIGHTGRAY)
    }

    fn new(text: String, color: Color) -> Message {
        Message {
            text,
            color,
            age: 0.0,
        }
    }
}

/// What the status line reports; recomputed every frame so that validity
/// follows the brush instead of lagging behind it (a few thousand cells at
/// most, far cheaper than a frame).
struct Stats {
    open: usize,
    dead_ends: usize,
    verdict: Result<(), String>,
}

impl Stats {
    fn of(map: &Map) -> Stats {
        Stats {
            open: map.maze.open_cells().len(),
            dead_ends: map.maze.dead_ends(),
            verdict: map.validate(),
        }
    }
}

fn cell_of(x: f32, y: f32) -> (i32, i32) {
    (x.floor() as i32, y.floor() as i32)
}

impl Editor {
    fn new(path: String, map: Map, seed: u64) -> Editor {
        Editor {
            path,
            map,
            level: 1,
            arena: ALL_ARENA_SIZES.len() - 1,
            seed,
            tool: Tool::Paint,
            pickup: 0,
            prop: 0,
            message: None,
        }
    }

    fn next_seed(&mut self) -> u64 {
        self.seed = self.seed.wrapping_add(1);
        self.seed
    }

    fn pickup_kind(&self) -> PickupKind {
        let kinds = pickup_kinds();
        kinds[self.pickup % kinds.len()]
    }

    /// The prop the prop tool places, None in a theme without props.
    fn prop_kind(&self) -> Option<&'static str> {
        let names = self.map.theme.prop_names();
        (!names.is_empty()).then(|| names[self.prop % names.len()])
    }

    /// What Tab and the wheel step through for the current tool.
    fn cycle_kind(&mut self, delta: i32) {
        match self.tool {
            Tool::Pickup => self.pickup = cycle(self.pickup, pickup_kinds().len(), delta),
            Tool::Prop => self.prop = cycle(self.prop, self.map.theme.prop_names().len(), delta),
            _ => {}
        }
    }

    fn select(&mut self, tool: Tool) {
        self.tool = tool;
        if tool == Tool::Prop && self.prop_kind().is_none() {
            self.message = Some(Message::info(
                "the classic theme has no props: press T for another theme".to_string(),
            ));
        }
    }

    fn save(&mut self) {
        // The border is the wall the players can never cross, so fix it first.
        self.map.maze.seal_borders();
        self.drop_buried_items();
        // The server refuses a map it cannot play; refuse it here, where the
        // person can still repair it.
        if let Err(error) = self.map.validate() {
            self.message = Some(Message::error(format!("not saved: {error}")));
            return;
        }

        let parent = std::path::Path::new(&self.path)
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty());
        if let Some(parent) = parent {
            if let Err(error) = std::fs::create_dir_all(parent) {
                self.message = Some(Message::error(format!("{}: {error}", parent.display())));
                return;
            }
        }

        self.message = Some(match self.map.save_to_file(&self.path) {
            Ok(()) => Message::ok(format!("saved to {}", self.path)),
            Err(error) => Message::error(error),
        });
    }

    fn load(&mut self) {
        match Map::load_from_file(&self.path) {
            Ok(map) => {
                self.map = map;
                self.message = Some(Message::ok(format!("loaded {}", self.path)));
            }
            Err(error) => self.message = Some(Message::error(error)),
        }
    }

    fn generate(&mut self, level: u32) {
        self.level = level;
        self.map = Map::generated(level);
        self.message = Some(Message::info(format!(
            "generated level {level} ({} theme)",
            self.map.theme.code()
        )));
    }

    /// The next arena size with a fresh seed, in the current theme.
    fn generate_arena(&mut self) {
        self.arena = (self.arena + 1) % ALL_ARENA_SIZES.len();
        let size = ALL_ARENA_SIZES[self.arena];
        let seed = self.next_seed();
        self.map = arena_map(size, seed, self.map.theme);
        self.message = Some(Message::info(format!(
            "generated a {} arena, seed {seed} ({} theme)",
            size.code(),
            self.map.theme.code()
        )));
    }

    /// Resize by `delta` on both axes; the overlap is kept, anchored on the
    /// top left corner, and anything new is solid rock.
    fn resize(&mut self, delta: i32) {
        let old = &self.map.maze;
        let width = (old.width as i32 + delta).clamp(MIN_SIZE, MAX_SIZE) as usize;
        let height = (old.height as i32 + delta).clamp(MIN_SIZE, MAX_SIZE) as usize;
        if width == old.width && height == old.height {
            self.message = Some(Message::info(format!(
                "size stays between {MIN_SIZE} and {MAX_SIZE}"
            )));
            return;
        }

        let mut resized = Maze::solid(width, height);
        for y in 0..height.min(old.height) as i32 {
            for x in 0..width.min(old.width) as i32 {
                resized.set_wall(x, y, old.is_wall(x, y));
            }
        }
        // Shrinking cuts through the old interior, so the new ring needs sealing.
        resized.seal_borders();
        self.map.maze = resized;
        self.drop_buried_items();
        self.message = Some(Message::info(format!("resized to {width}x{height}")));
    }

    fn clear(&mut self) {
        self.map.maze = Maze::solid(self.map.maze.width, self.map.maze.height);
        self.drop_buried_items();
        self.message = Some(Message::info("cleared to solid rock".to_string()));
    }

    fn fill(&mut self) {
        for y in 0..self.map.maze.height as i32 {
            for x in 0..self.map.maze.width as i32 {
                self.map.maze.set_wall(x, y, false);
            }
        }
        self.map.maze.seal_borders();
        self.drop_buried_items();
        self.message = Some(Message::info("filled: one open room".to_string()));
    }

    /// Props belong to a theme: switching keeps the ones the new theme also
    /// has (a barrel is a barrel) and drops the rest.
    fn cycle_theme(&mut self) {
        let at = ALL_THEMES.iter().position(|&t| t == self.map.theme).unwrap_or(0);
        let theme = ALL_THEMES[(at + 1) % ALL_THEMES.len()];
        let names = theme.prop_names();
        let before = self.map.props.len();
        self.map.props.retain(|p| names.contains(&p.kind.as_str()));
        self.map.theme = theme;
        self.prop = 0;
        let dropped = before - self.map.props.len();
        let note = if dropped > 0 {
            format!(": dropped {dropped} props it has no model for, D decorates again")
        } else {
            String::new()
        };
        self.message = Some(Message::info(format!("theme {}{note}", theme.code())));
    }

    fn decorate(&mut self) {
        if self.map.theme == Theme::Classic {
            self.message = Some(Message::info(
                "the classic theme has no props: press T for another theme".to_string(),
            ));
            return;
        }
        let seed = self.next_seed();
        self.map.decorate(seed);
        self.message = Some(Message::info(format!(
            "decorated with {} props (seed {seed})",
            self.map.props.len()
        )));
    }

    fn auto_place(&mut self) {
        self.map.auto_place();
        self.message = Some(Message::info(format!(
            "placed {} spawns and {} pickups",
            self.map.spawns.len(),
            self.map.pickups.len()
        )));
    }

    /// Anything left standing inside a wall after the grid changed.
    fn drop_buried_items(&mut self) {
        let maze = &self.map.maze;
        let open = |(x, y): (i32, i32)| !maze.is_wall(x, y);
        self.map.spawns.retain(|&(x, y)| open(cell_of(x, y)));
        self.map
            .pickups
            .retain(|p| open((p.cell.0 as i32, p.cell.1 as i32)));
        self.map.props.retain(|p| open(cell_of(p.x, p.y)));
    }

    /// Paint one cell; a new wall takes whatever stood in the cell with it.
    fn paint(&mut self, x: i32, y: i32, wall: bool) {
        paint_cell(&mut self.map.maze, x, y, wall);
        if wall {
            self.erase(x, y);
        }
    }

    fn paint_stroke(&mut self, from: (i32, i32), to: (i32, i32), wall: bool) {
        paint_line(&mut self.map.maze, from.0, from.1, to.0, to.1, wall);
        if wall {
            self.drop_buried_items();
        }
    }

    fn open_cell(&mut self, x: i32, y: i32) -> bool {
        if self.map.maze.is_wall(x, y) {
            self.message = Some(Message::error("that cell is a wall: paint floor first".to_string()));
            return false;
        }
        true
    }

    /// One spawn or one pickup per cell: placing either replaces the other.
    fn place_spawn(&mut self, x: i32, y: i32) {
        if !self.open_cell(x, y) {
            return;
        }
        self.remove_pickup(x, y);
        if !self.map.spawns.iter().any(|&(sx, sy)| cell_of(sx, sy) == (x, y)) {
            self.map.spawns.push((x as f32 + 0.5, y as f32 + 0.5));
        }
    }

    fn place_pickup(&mut self, x: i32, y: i32) {
        if !self.open_cell(x, y) {
            return;
        }
        self.remove_spawn(x, y);
        self.remove_pickup(x, y);
        self.map.pickups.push(PickupSpot {
            kind: self.pickup_kind(),
            cell: (x as u32, y as u32),
        });
    }

    /// A prop at the point (x, y), snapped against the nearest wall.
    fn place_prop(&mut self, x: f32, y: f32) {
        let Some(kind) = self.prop_kind() else {
            self.message = Some(Message::info(
                "the classic theme has no props: press T for another theme".to_string(),
            ));
            return;
        };
        match self.map.prop_against_wall(kind, x, y) {
            Some(prop) => self.map.props.push(prop),
            None => {
                self.message = Some(Message::error("that cell is a wall: paint floor first".to_string()));
            }
        }
    }

    fn remove_spawn(&mut self, x: i32, y: i32) {
        self.map.spawns.retain(|&(sx, sy)| cell_of(sx, sy) != (x, y));
    }

    fn remove_pickup(&mut self, x: i32, y: i32) {
        self.map
            .pickups
            .retain(|p| (p.cell.0 as i32, p.cell.1 as i32) != (x, y));
    }

    fn remove_props(&mut self, x: i32, y: i32) {
        self.map.props.retain(|p| cell_of(p.x, p.y) != (x, y));
    }

    /// Everything placed in the cell; the grid stays as it is.
    fn erase(&mut self, x: i32, y: i32) {
        self.remove_spawn(x, y);
        self.remove_pickup(x, y);
        self.remove_props(x, y);
    }
}

/// Where the grid sits on screen, recomputed per frame so the same numbers
/// drive both drawing and the mouse mapping.
struct Layout {
    origin_x: f32,
    origin_y: f32,
    cell: f32,
}

impl Layout {
    fn of(maze: &Maze) -> Layout {
        let area_width = screen_width() - PANEL_WIDTH - PADDING * 2.0;
        let area_height = screen_height() - STATUS_HEIGHT - PADDING * 2.0;
        let cell = (area_width / maze.width as f32).min(area_height / maze.height as f32);
        Layout {
            origin_x: PADDING + (area_width - cell * maze.width as f32) / 2.0,
            origin_y: PADDING + (area_height - cell * maze.height as f32) / 2.0,
            cell,
        }
    }

    /// Screen pixel -> map coordinates (cells, fractional).
    fn point_at(&self, px: f32, py: f32) -> (f32, f32) {
        ((px - self.origin_x) / self.cell, (py - self.origin_y) / self.cell)
    }

    /// Screen pixel -> cell, or None outside the grid. floor() matters: a
    /// pixel left of the grid must stay negative instead of truncating onto 0.
    fn cell_at(&self, maze: &Maze, px: f32, py: f32) -> Option<(i32, i32)> {
        let (x, y) = self.point_at(px, py);
        let (x, y) = (x.floor(), y.floor());
        if x < 0.0 || y < 0.0 || x >= maze.width as f32 || y >= maze.height as f32 {
            return None;
        }
        Some((x as i32, y as i32))
    }

    fn screen(&self, x: f32, y: f32) -> (f32, f32) {
        (self.origin_x + x * self.cell, self.origin_y + y * self.cell)
    }
}

async fn edit(mut editor: Editor) {
    // Cell acted on during the previous frame, so a drag makes a stroke.
    let mut last_cell: Option<(i32, i32)> = None;

    loop {
        if is_key_pressed(KeyCode::Escape) {
            return; // macroquad closes the window when this future ends
        }

        let layout = Layout::of(&editor.map.maze);
        let (mouse_x, mouse_y) = mouse_position();
        let hovered = layout.cell_at(&editor.map.maze, mouse_x, mouse_y);
        let point = layout.point_at(mouse_x, mouse_y);

        mouse(&mut editor, hovered, point, &mut last_cell);
        keyboard(&mut editor);

        let stats = Stats::of(&editor.map);
        clear_background(Color::new(0.04, 0.04, 0.06, 1.0));
        draw_grid(&editor.map.maze, &layout, hovered);
        draw_items(&editor.map, &layout);
        draw_preview(&editor, &layout, hovered, point);
        draw_panel(&editor);
        draw_status(&editor, &stats, hovered);

        if let Some(message) = &mut editor.message {
            message.age += get_frame_time();
            if message.age > MESSAGE_SECONDS {
                editor.message = None;
            }
        }

        next_frame().await;
    }
}

/// What the buttons do depends on the tool. Painting and erasing follow a
/// drag; placing happens once per click.
fn mouse(editor: &mut Editor, hovered: Option<(i32, i32)>, point: (f32, f32), last_cell: &mut Option<(i32, i32)>) {
    let (_, wheel) = mouse_wheel();
    if wheel != 0.0 {
        editor.cycle_kind(if wheel > 0.0 { -1 } else { 1 });
    }

    let left = is_mouse_button_down(MouseButton::Left);
    let right = is_mouse_button_down(MouseButton::Right);
    if !left && !right {
        *last_cell = None;
        return;
    }
    let Some((x, y)) = hovered else {
        *last_cell = None;
        return;
    };
    let clicked = is_mouse_button_pressed(MouseButton::Left) || is_mouse_button_pressed(MouseButton::Right);

    match editor.tool {
        Tool::Paint => match *last_cell {
            // Fill the gap a fast drag leaves between two frames.
            Some(from) => editor.paint_stroke(from, (x, y), right && !left),
            None => editor.paint(x, y, right && !left),
        },
        Tool::Erase => editor.erase(x, y),
        Tool::Spawn if clicked => {
            if left {
                editor.place_spawn(x, y);
            } else {
                editor.remove_spawn(x, y);
            }
        }
        Tool::Pickup if clicked => {
            if left {
                editor.place_pickup(x, y);
            } else {
                editor.remove_pickup(x, y);
            }
        }
        Tool::Prop if clicked => {
            if left {
                editor.place_prop(point.0, point.1);
            } else {
                editor.remove_props(x, y);
            }
        }
        _ => {}
    }
    *last_cell = Some((x, y));
}

/// The outer ring keeps the players inside, so it never takes floor paint.
fn paint_cell(maze: &mut Maze, x: i32, y: i32, wall: bool) {
    let border = x <= 0 || y <= 0 || x >= maze.width as i32 - 1 || y >= maze.height as i32 - 1;
    if !wall && border {
        return;
    }
    maze.set_wall(x, y, wall);
}

fn paint_line(maze: &mut Maze, from_x: i32, from_y: i32, to_x: i32, to_y: i32, wall: bool) {
    let steps = (to_x - from_x).abs().max((to_y - from_y).abs()).max(1);
    for step in 0..=steps {
        let x = from_x + (to_x - from_x) * step / steps;
        let y = from_y + (to_y - from_y) * step / steps;
        paint_cell(maze, x, y, wall);
    }
}

fn keyboard(editor: &mut Editor) {
    // Ctrl+S also presses S, so one branch covers both spellings of save.
    if is_key_pressed(KeyCode::S) {
        editor.save();
    }
    if is_key_pressed(KeyCode::L) {
        editor.load();
    }
    for &(tool, _, key) in &TOOLS {
        if is_key_pressed(key) {
            editor.select(tool);
        }
    }
    if is_key_pressed(KeyCode::Q) {
        let next = editor.tool.next();
        editor.select(next);
    }
    if is_key_pressed(KeyCode::Tab) {
        let back = is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift);
        editor.cycle_kind(if back { -1 } else { 1 });
    }
    if is_key_pressed(KeyCode::T) {
        editor.cycle_theme();
    }
    if is_key_pressed(KeyCode::A) {
        editor.generate_arena();
    }
    if is_key_pressed(KeyCode::G) {
        let level = editor.level % 3 + 1;
        editor.generate(level);
    }
    for (key, level) in [(KeyCode::Key1, 1), (KeyCode::Key2, 2), (KeyCode::Key3, 3)] {
        if is_key_pressed(key) {
            editor.generate(level);
        }
    }
    if is_key_pressed(KeyCode::D) {
        editor.decorate();
    }
    if is_key_pressed(KeyCode::P) {
        editor.auto_place();
    }
    if is_key_pressed(KeyCode::C) {
        editor.clear();
    }
    if is_key_pressed(KeyCode::F) {
        editor.fill();
    }
    // '+' needs Shift on most layouts, so '=' and the keypad are accepted too.
    if is_key_pressed(KeyCode::Equal) || is_key_pressed(KeyCode::KpAdd) {
        editor.resize(SIZE_STEP);
    }
    if is_key_pressed(KeyCode::Minus) || is_key_pressed(KeyCode::KpSubtract) {
        editor.resize(-SIZE_STEP);
    }
}

fn draw_grid(maze: &Maze, layout: &Layout, hovered: Option<(i32, i32)>) {
    let (width, height) = (maze.width as f32, maze.height as f32);

    for y in 0..maze.height {
        for x in 0..maze.width {
            let color = if maze.is_wall(x as i32, y as i32) {
                WALL_COLOR
            } else {
                FLOOR_COLOR
            };
            let (px, py) = layout.screen(x as f32, y as f32);
            draw_rectangle(px, py, layout.cell, layout.cell, color);
        }
    }

    // Grid lines last so they stay visible over both kinds of cell.
    for x in 0..=maze.width {
        let (px, top) = layout.screen(x as f32, 0.0);
        draw_line(px, top, px, top + height * layout.cell, 1.0, GRID_COLOR);
    }
    for y in 0..=maze.height {
        let (left, py) = layout.screen(0.0, y as f32);
        draw_line(left, py, left + width * layout.cell, py, 1.0, GRID_COLOR);
    }

    if let Some((x, y)) = hovered {
        let (px, py) = layout.screen(x as f32, y as f32);
        draw_rectangle_lines(px, py, layout.cell, layout.cell, 2.0, KEY_COLOR);
    }
}

/// Text centred on a point, sized to the cell.
fn draw_label(text: &str, cx: f32, cy: f32, size: f32, color: Color) {
    let font = size.round() as u16;
    let dims = measure_text(text, None, font, 1.0);
    draw_text(text, cx - dims.width / 2.0, cy + dims.offset_y / 2.0 - 1.0, size, color);
}

fn draw_spawn(cx: f32, cy: f32, r: f32) {
    draw_triangle(
        vec2(cx, cy - r),
        vec2(cx - r * 0.87, cy + r * 0.6),
        vec2(cx + r * 0.87, cy + r * 0.6),
        SPAWN_COLOR,
    );
}

fn draw_pickup(kind: PickupKind, cx: f32, cy: f32, r: f32, alpha: f32) {
    let (color, label) = pickup_look(kind);
    draw_circle(cx, cy, r, Color { a: alpha, ..color });
    draw_label(label, cx, cy, r * 1.1, Color::new(0.0, 0.0, 0.0, alpha));
}

/// A small diamond with a tick toward the way the prop faces.
fn draw_prop(cx: f32, cy: f32, yaw: f32, r: f32, alpha: f32) {
    let color = Color { a: alpha, ..PROP_COLOR };
    draw_poly(cx, cy, 4, r, 45.0, color);
    draw_line(cx, cy, cx + yaw.cos() * r * 1.8, cy + yaw.sin() * r * 1.8, 2.0, Color { a: alpha, ..ORANGE });
}

fn draw_items(map: &Map, layout: &Layout) {
    let cell = layout.cell;
    for &(x, y) in &map.spawns {
        let (cx, cy) = layout.screen(x, y);
        draw_spawn(cx, cy, cell * 0.38);
    }
    for p in &map.pickups {
        let (x, y) = p.position();
        let (cx, cy) = layout.screen(x, y);
        draw_pickup(p.kind, cx, cy, cell * 0.36, 1.0);
    }
    // Names only where they fit; the glyph alone still shows where it is.
    let named = cell >= 22.0;
    for p in &map.props {
        let (cx, cy) = layout.screen(p.x, p.y);
        draw_prop(cx, cy, p.yaw, cell * 0.14, 1.0);
        if named {
            let name: String = p.kind.chars().take(5).collect();
            draw_label(&name, cx, cy + cell * 0.3, cell * 0.32, Color::new(1.0, 0.94, 0.7, 0.9));
        }
    }
}

/// A ghost of what a click would place.
fn draw_preview(editor: &Editor, layout: &Layout, hovered: Option<(i32, i32)>, point: (f32, f32)) {
    let Some((x, y)) = hovered else {
        return;
    };
    if editor.map.maze.is_wall(x, y) {
        return;
    }
    let (cx, cy) = layout.screen(x as f32 + 0.5, y as f32 + 0.5);
    match editor.tool {
        Tool::Pickup => draw_pickup(editor.pickup_kind(), cx, cy, layout.cell * 0.36, 0.45),
        Tool::Spawn => draw_circle_lines(cx, cy, layout.cell * 0.4, 2.0, SPAWN_COLOR),
        Tool::Prop => {
            let prop = editor
                .prop_kind()
                .and_then(|kind| editor.map.prop_against_wall(kind, point.0, point.1));
            if let Some(prop) = prop {
                let (px, py) = layout.screen(prop.x, prop.y);
                draw_prop(px, py, prop.yaw, layout.cell * 0.14, 0.5);
            }
        }
        Tool::Paint | Tool::Erase => {}
    }
}

fn draw_panel(editor: &Editor) {
    let left = screen_width() - PANEL_WIDTH;
    let height = screen_height() - STATUS_HEIGHT;
    draw_rectangle(left, 0.0, PANEL_WIDTH, height, PANEL_COLOR);
    draw_text("MAP EDITOR", left + 16.0, 34.0, 28.0, WHITE);

    let theme = editor.map.theme.code();
    draw_text(format!("theme  {theme}"), left + 16.0, 60.0, 20.0, WHITE);
    draw_text("T", left + PANEL_WIDTH - 30.0, 60.0, 20.0, KEY_COLOR);

    // Tools, the active one boxed, and what it places.
    let mut y = 88.0;
    for &(tool, key, _) in &TOOLS {
        if tool == editor.tool {
            draw_rectangle(left + 10.0, y - 15.0, PANEL_WIDTH - 20.0, 20.0, Color::new(1.0, 1.0, 1.0, 0.1));
        }
        draw_text(key, left + 16.0, y, 18.0, KEY_COLOR);
        let color = if tool == editor.tool { WHITE } else { LIGHTGRAY };
        draw_text(tool.name(), left + 44.0, y, 18.0, color);
        y += 20.0;
    }
    let kind = match editor.tool {
        Tool::Pickup => Some(editor.pickup_kind().code().to_string()),
        Tool::Prop => Some(editor.prop_kind().unwrap_or("none in classic").to_string()),
        _ => None,
    };
    if let Some(kind) = kind {
        draw_text(format!("< {kind} >   Tab / wheel"), left + 44.0, y, 18.0, KEY_COLOR);
    }
    y += 30.0;

    for &(key, action) in CONTROLS {
        draw_text(key, left + 16.0, y, 17.0, KEY_COLOR);
        draw_text(action, left + 128.0, y, 17.0, LIGHTGRAY);
        y += 19.0;
    }

    // Legend: which mark is which.
    y += 12.0;
    draw_rectangle(left + 16.0, y - 12.0, 14.0, 14.0, WALL_COLOR);
    draw_text("wall", left + 36.0, y, 17.0, LIGHTGRAY);
    draw_rectangle(left + 96.0, y - 12.0, 14.0, 14.0, FLOOR_COLOR);
    draw_rectangle_lines(left + 96.0, y - 12.0, 14.0, 14.0, 1.0, WHITE);
    draw_text("floor", left + 116.0, y, 17.0, LIGHTGRAY);
    draw_spawn(left + 188.0, y - 5.0, 8.0);
    draw_text("spawn", left + 200.0, y, 17.0, LIGHTGRAY);
    draw_prop(left + 264.0, y - 5.0, 0.0, 6.0, 1.0);
    draw_text("prop", left + 276.0, y, 17.0, LIGHTGRAY);
    y += 24.0;
    for (i, kind) in pickup_kinds().into_iter().enumerate() {
        let (column, row) = ((i % 3) as f32, (i / 3) as f32);
        let (cx, cy) = (left + 26.0 + column * 100.0, y + row * 24.0);
        draw_pickup(kind, cx, cy - 5.0, 9.0, 1.0);
        draw_text(kind.code(), cx + 14.0, cy, 17.0, LIGHTGRAY);
    }
}

fn draw_status(editor: &Editor, stats: &Stats, hovered: Option<(i32, i32)>) {
    let top = screen_height() - STATUS_HEIGHT;
    draw_rectangle(
        0.0,
        top,
        screen_width(),
        STATUS_HEIGHT,
        Color::new(0.0, 0.0, 0.0, 0.8),
    );

    let map = &editor.map;
    let at = hovered.map_or(String::new(), |(x, y)| format!("    cell {x} {y}"));
    let line = format!(
        "file: {}    grid: {}x{}    open: {}    dead ends: {}    spawns: {}    pickups: {}    props: {}{at}    ",
        editor.path,
        map.maze.width,
        map.maze.height,
        stats.open,
        stats.dead_ends,
        map.spawns.len(),
        map.pickups.len(),
        map.props.len()
    );
    draw_text(&line, 12.0, top + 24.0, 20.0, LIGHTGRAY);

    // Validity is what decides whether saving will be allowed.
    let (verdict, color) = match &stats.verdict {
        Ok(()) => ("VALID".to_string(), GREEN),
        Err(error) => (format!("INVALID - {error}"), RED),
    };
    let used = measure_text(&line, None, 20, 1.0).width;
    draw_text(&verdict, 12.0 + used, top + 24.0, 20.0, color);

    if let Some(message) = &editor.message {
        draw_text(&message.text, 12.0, top + 48.0, 20.0, message.color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor_on(text: &str) -> Editor {
        Editor::new("unused.map".into(), Map::parse_file(text, "test").unwrap(), 7)
    }

    const ROOM: &str = "#######\n#.....#\n#.....#\n#.....#\n#######\n@theme dungeon\n@spawn 1 1\n@pickup health 5 3\n";

    #[test]
    fn the_shipped_arena_is_playable() {
        // load_from_file already rejects an empty or disconnected maze.
        let arena = Maze::load_from_file("mazes/arena.maze").expect("mazes/arena.maze must load");
        assert!(arena.is_connected());
        assert_eq!((arena.width, arena.height), (17, 17));
        for x in 0..arena.width as i32 {
            assert!(arena.is_wall(x, 0) && arena.is_wall(x, arena.height as i32 - 1));
        }
        for y in 0..arena.height as i32 {
            assert!(arena.is_wall(0, y) && arena.is_wall(arena.width as i32 - 1, y));
        }
    }

    #[test]
    fn painting_never_opens_the_border() {
        let mut maze = Maze::solid(9, 9);
        paint_cell(&mut maze, 0, 4, false);
        paint_cell(&mut maze, 4, 8, false);
        assert!(maze.is_wall(0, 4) && maze.is_wall(4, 8));
        paint_cell(&mut maze, 4, 4, false);
        assert!(!maze.is_wall(4, 4));
    }

    #[test]
    fn a_drag_paints_every_cell_it_crosses() {
        let mut maze = Maze::solid(11, 11);
        paint_line(&mut maze, 1, 1, 9, 1, false);
        for x in 1..=9 {
            assert!(!maze.is_wall(x, 1), "cell {x} was skipped");
        }
    }

    #[test]
    fn tools_and_kinds_cycle_and_wrap() {
        let mut tool = Tool::Paint;
        let mut seen = Vec::new();
        for _ in 0..TOOLS.len() {
            seen.push(tool);
            tool = tool.next();
        }
        assert_eq!(tool, Tool::Paint, "Q comes back round");
        assert_eq!(seen, TOOLS.map(|(t, _, _)| t).to_vec());

        assert_eq!(cycle(0, 9, -1), 8);
        assert_eq!(cycle(8, 9, 1), 0);
        assert_eq!(cycle(3, 9, 2), 5);
        assert_eq!(cycle(0, 0, 1), 0);

        let mut editor = editor_on(ROOM);
        editor.tool = Tool::Pickup;
        let kinds = pickup_kinds();
        assert_eq!(kinds.len(), 4 + ALL_WEAPONS.len());
        for expected in kinds.iter().skip(1).chain(kinds.first()) {
            editor.cycle_kind(1);
            assert_eq!(editor.pickup_kind(), *expected);
        }
        editor.tool = Tool::Prop;
        editor.cycle_kind(-1);
        assert_eq!(editor.prop_kind(), Theme::Dungeon.prop_names().last().copied());
    }

    #[test]
    fn placing_replaces_and_erasing_clears_a_cell() {
        let mut editor = editor_on(ROOM);
        // A pickup on the spawn's cell replaces the spawn, and vice versa.
        editor.tool = Tool::Pickup;
        editor.pickup = pickup_kinds()
            .iter()
            .position(|&k| k == PickupKind::Weapon(Weapon::Rocket))
            .unwrap();
        editor.place_pickup(1, 1);
        assert!(editor.map.spawns.is_empty());
        assert_eq!(editor.map.pickups.len(), 2);
        editor.place_spawn(5, 3);
        assert_eq!(editor.map.pickups.len(), 1);
        assert_eq!(editor.map.spawns, vec![(5.5, 3.5)]);
        // Placing the same spawn twice keeps one.
        editor.place_spawn(5, 3);
        assert_eq!(editor.map.spawns.len(), 1);
        // Nothing goes into a wall.
        editor.place_spawn(0, 0);
        editor.place_pickup(0, 2);
        assert_eq!((editor.map.spawns.len(), editor.map.pickups.len()), (1, 1));

        // A prop snaps against the wall and uses the theme's models.
        editor.tool = Tool::Prop;
        editor.place_prop(3.5, 1.1);
        let prop = editor.map.props.last().unwrap().clone();
        assert!(Theme::Dungeon.prop_names().contains(&prop.kind.as_str()));
        assert!(prop.y < 1.3, "{prop:?}");

        editor.place_spawn(3, 1);
        editor.erase(3, 1);
        assert!(editor.map.props.is_empty());
        assert!(!editor.map.spawns.iter().any(|&(x, y)| cell_of(x, y) == (3, 1)));

        // Painting a wall over an item takes the item with it.
        editor.paint(1, 1, true);
        assert!(editor.map.pickups.iter().all(|p| p.cell != (1, 1)));
        editor.map.validate().unwrap();
    }

    #[test]
    fn a_new_theme_keeps_only_the_props_it_has() {
        let mut editor = editor_on(ROOM);
        editor.place_prop(1.1, 3.9); // dungeon: barrel
        editor.prop = Theme::Dungeon.prop_names().iter().position(|&n| n == "brazier").unwrap();
        editor.place_prop(5.9, 1.1);
        assert_eq!(editor.map.props.len(), 2);
        editor.cycle_theme(); // dungeon -> neon: neither exists there
        assert_eq!(editor.map.theme, Theme::Neon);
        assert!(editor.map.props.is_empty());
        editor.cycle_theme(); // -> classic: no props at all
        editor.place_prop(1.1, 1.1);
        assert!(editor.map.props.is_empty());
        editor.decorate();
        assert!(editor.map.props.is_empty());
    }

    #[test]
    fn generators_fill_the_whole_map() {
        let mut editor = editor_on(ROOM);
        editor.generate_arena();
        assert_eq!(editor.map.maze.width, ALL_ARENA_SIZES[0].side());
        assert!(editor.map.validate().is_ok() && !editor.map.props.is_empty());
        let first = editor.map.maze.clone();
        editor.generate_arena();
        assert_eq!(editor.map.maze.width, ALL_ARENA_SIZES[1].side());
        assert_ne!(editor.map.maze, first);

        editor.generate(3);
        assert_eq!(editor.map.maze, mfps::maze::generate(3));
        editor.map.spawns.clear();
        editor.auto_place();
        assert!(!editor.map.spawns.is_empty());
        editor.decorate();
        editor.map.validate().unwrap();
    }

    #[test]
    fn resizing_and_clearing_drop_items_left_in_walls() {
        let mut editor = editor_on(ROOM); // 7x5
        editor.resize(SIZE_STEP);
        assert_eq!((editor.map.maze.width, editor.map.maze.height), (9, 7));
        editor.fill();
        editor.place_spawn(7, 5);
        assert!(editor.map.spawns.contains(&(7.5, 5.5)));
        // Back to 7 wide: column 7 is gone, and so is the spawn on it.
        editor.resize(-SIZE_STEP);
        assert_eq!((editor.map.maze.width, editor.map.maze.height), (7, 7));
        assert!(!editor.map.spawns.contains(&(7.5, 5.5)));
        editor.map.validate().unwrap();
        // At the minimum already: nothing changes.
        editor.resize(-SIZE_STEP);
        assert_eq!(editor.map.maze.width, 7);
        editor.clear();
        assert!(editor.map.spawns.is_empty() && editor.map.pickups.is_empty());
    }

    #[test]
    fn an_edited_map_survives_the_file_format() {
        let mut editor = editor_on(ROOM);
        editor.place_spawn(3, 2);
        editor.pickup = 4; // the first weapon
        editor.place_pickup(2, 3);
        editor.place_prop(5.8, 3.8);
        editor.cycle_theme();
        editor.cycle_theme();
        editor.cycle_theme(); // back round to facility
        editor.place_prop(1.2, 2.5);
        let text = editor.map.to_file_text();
        let back = Map::parse_file(&text, "x").unwrap();
        assert_eq!(back.theme, editor.map.theme);
        assert_eq!(back.maze, editor.map.maze);
        assert_eq!(back.spawns, editor.map.spawns);
        assert_eq!(back.pickups, editor.map.pickups);
        assert_eq!(back.props, editor.map.props);
    }

    #[test]
    fn saving_refuses_a_broken_map_and_writes_a_good_one() {
        let dir = std::env::temp_dir().join(format!("mfps-editor-test-{}", std::process::id()));
        let path = dir.join("saved.map");
        let mut editor = editor_on(ROOM);
        editor.path = path.to_string_lossy().into_owned();
        // A wall splitting the room in two: not saved.
        for y in 1..4 {
            editor.paint(3, y, true);
        }
        editor.save();
        assert!(!path.exists());
        editor.paint(3, 2, false);
        editor.save();
        let back = Map::load_from_file(&editor.path).unwrap();
        assert_eq!(back.maze, editor.map.maze);
        assert_eq!(back.pickups, editor.map.pickups);
        std::fs::remove_dir_all(dir).ok();
    }
}
