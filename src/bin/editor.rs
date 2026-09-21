//! Maze editor (bonus: "custom maze editing functionality is available to
//! players"). Paint a level with the mouse, watch live whether it is still
//! playable and save it as the plain text file the server loads.
//!
//! `cargo run --bin editor -- [file]` (the file defaults to mazes/custom.maze)

use macroquad::prelude::*;

use mfps::maze::{self, Maze};

const DEFAULT_PATH: &str = "mazes/custom.maze";
/// The subject's levels are odd-sized; +/- keeps that parity by stepping by 2.
const SIZE_STEP: i32 = 2;
const MIN_SIZE: i32 = 7;
const MAX_SIZE: i32 = 41;

const PANEL_WIDTH: f32 = 272.0;
const STATUS_HEIGHT: f32 = 62.0;
const PADDING: f32 = 16.0;
/// A message is a reaction to a key press, not permanent state: it fades out.
const MESSAGE_SECONDS: f32 = 8.0;

const WALL_COLOR: Color = Color::new(0.62, 0.68, 0.80, 1.0);
const FLOOR_COLOR: Color = Color::new(0.10, 0.11, 0.14, 1.0);
const GRID_COLOR: Color = Color::new(1.0, 1.0, 1.0, 0.08);
const PANEL_COLOR: Color = Color::new(0.07, 0.08, 0.11, 1.0);
const KEY_COLOR: Color = Color::new(0.95, 0.84, 0.42, 1.0);

/// Single source of truth for the help panel and the console listing.
const CONTROLS: &[(&str, &str)] = &[
    ("left click / drag", "paint floor"),
    ("right click / drag", "paint wall"),
    ("S  or  Ctrl+S", "save to the file"),
    ("L", "load / reload the file"),
    ("G", "generate the next level"),
    ("1 / 2 / 3", "generate that level"),
    ("C", "clear: all walls"),
    ("F", "fill: all floor"),
    ("+ / = / -", "grow / shrink by 2"),
    ("Escape", "quit"),
];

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

    // An existing file is edited, anything else starts from a generated level.
    let (maze, message) = if std::path::Path::new(&path).exists() {
        match Maze::load_from_file(&path) {
            Ok(maze) => (maze, Message::ok(format!("loaded {path}"))),
            Err(error) => (maze::generate(1), Message::error(error)),
        }
    } else {
        (
            maze::generate(1),
            Message::info(format!("{path} does not exist yet: starting from level 1")),
        )
    };

    let editor = Editor {
        path,
        maze,
        level: 1,
        message: Some(message),
    };

    macroquad::Window::from_config(
        Conf {
            window_title: "maze wars - editor".to_string(),
            window_width: 1024,
            window_height: 768,
            window_resizable: false,
            ..Default::default()
        },
        edit(editor),
    );
}

fn print_controls() {
    println!("maze editor - usage: cargo run --bin editor -- [file]");
    println!("              the file defaults to {DEFAULT_PATH}");
    println!("controls:");
    for &(key, action) in CONTROLS {
        println!("  {key:<20}{action}");
    }
    println!("a maze is only saved when every open cell can be reached.");
}

struct Editor {
    path: String,
    maze: Maze,
    /// Last level handed to the generator, so `G` can cycle 1 -> 2 -> 3 -> 1.
    level: u32,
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
    connected: bool,
}

impl Stats {
    fn of(maze: &Maze) -> Stats {
        Stats {
            open: maze.open_cells().len(),
            dead_ends: maze.dead_ends(),
            connected: maze.is_connected(),
        }
    }
}

impl Editor {
    fn save(&mut self) {
        // The border is the wall the players can never cross, so fix it first.
        self.maze.seal_borders();
        // The server refuses a maze it cannot play; refuse it here, where the
        // person can still repair it.
        if self.maze.open_cells().is_empty() {
            self.message = Some(Message::error(
                "not saved: the maze has no open cell, paint some floor first".to_string(),
            ));
            return;
        }
        if !self.maze.is_connected() {
            self.message = Some(Message::error(
                "not saved: some open areas cannot be reached, connect them first".to_string(),
            ));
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

        self.message = Some(match self.maze.save_to_file(&self.path) {
            Ok(()) => Message::ok(format!("saved to {}", self.path)),
            Err(error) => Message::error(error),
        });
    }

    fn load(&mut self) {
        match Maze::load_from_file(&self.path) {
            Ok(maze) => {
                self.maze = maze;
                self.message = Some(Message::ok(format!("loaded {}", self.path)));
            }
            Err(error) => self.message = Some(Message::error(error)),
        }
    }

    fn generate(&mut self, level: u32) {
        self.level = level;
        self.maze = maze::generate(level);
        self.message = Some(Message::info(format!("generated level {level}")));
    }

    /// Resize by `delta` on both axes; the overlap is kept, anchored on the
    /// top left corner, and anything new is solid rock.
    fn resize(&mut self, delta: i32) {
        let width = (self.maze.width as i32 + delta).clamp(MIN_SIZE, MAX_SIZE) as usize;
        let height = (self.maze.height as i32 + delta).clamp(MIN_SIZE, MAX_SIZE) as usize;
        if width == self.maze.width && height == self.maze.height {
            self.message = Some(Message::info(format!(
                "size stays between {MIN_SIZE} and {MAX_SIZE}"
            )));
            return;
        }

        let mut resized = Maze::solid(width, height);
        for y in 0..height.min(self.maze.height) as i32 {
            for x in 0..width.min(self.maze.width) as i32 {
                resized.set_wall(x, y, self.maze.is_wall(x, y));
            }
        }
        // Shrinking cuts through the old interior, so the new ring needs sealing.
        resized.seal_borders();
        self.maze = resized;
        self.message = Some(Message::info(format!("resized to {width}x{height}")));
    }

    fn clear(&mut self) {
        self.maze = Maze::solid(self.maze.width, self.maze.height);
        self.message = Some(Message::info("cleared to solid rock".to_string()));
    }

    fn fill(&mut self) {
        for y in 0..self.maze.height as i32 {
            for x in 0..self.maze.width as i32 {
                self.maze.set_wall(x, y, false);
            }
        }
        self.maze.seal_borders();
        self.message = Some(Message::info("filled: one open room".to_string()));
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

    /// Screen pixel -> cell, or None outside the grid. floor() matters: a
    /// pixel left of the grid must stay negative instead of truncating onto 0.
    fn cell_at(&self, maze: &Maze, px: f32, py: f32) -> Option<(i32, i32)> {
        let x = ((px - self.origin_x) / self.cell).floor();
        let y = ((py - self.origin_y) / self.cell).floor();
        if x < 0.0 || y < 0.0 || x >= maze.width as f32 || y >= maze.height as f32 {
            return None;
        }
        Some((x as i32, y as i32))
    }
}

async fn edit(mut editor: Editor) {
    // Cell painted on the previous frame, so a drag paints a stroke.
    let mut last_painted: Option<(i32, i32)> = None;

    loop {
        if is_key_pressed(KeyCode::Escape) {
            return; // macroquad closes the window when this future ends
        }

        let layout = Layout::of(&editor.maze);
        let (mouse_x, mouse_y) = mouse_position();
        let hovered = layout.cell_at(&editor.maze, mouse_x, mouse_y);

        paint(&mut editor, hovered, &mut last_painted);
        keyboard(&mut editor);

        let stats = Stats::of(&editor.maze);
        clear_background(Color::new(0.04, 0.04, 0.06, 1.0));
        draw_grid(&editor.maze, &layout, hovered);
        draw_panel();
        draw_status(&editor, &stats);

        if let Some(message) = &mut editor.message {
            message.age += get_frame_time();
            if message.age > MESSAGE_SECONDS {
                editor.message = None;
            }
        }

        next_frame().await;
    }
}

/// Left paints floor, right paints wall, both while the button is held.
fn paint(editor: &mut Editor, hovered: Option<(i32, i32)>, last_painted: &mut Option<(i32, i32)>) {
    let wall = if is_mouse_button_down(MouseButton::Left) {
        false
    } else if is_mouse_button_down(MouseButton::Right) {
        true
    } else {
        *last_painted = None;
        return;
    };

    if let Some((x, y)) = hovered {
        match *last_painted {
            // Fill the gap a fast drag leaves between two frames.
            Some((from_x, from_y)) => paint_line(&mut editor.maze, from_x, from_y, x, y, wall),
            None => paint_cell(&mut editor.maze, x, y, wall),
        }
    }
    *last_painted = hovered;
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
    if is_key_pressed(KeyCode::G) {
        let level = editor.level % 3 + 1;
        editor.generate(level);
    }
    for (key, level) in [(KeyCode::Key1, 1), (KeyCode::Key2, 2), (KeyCode::Key3, 3)] {
        if is_key_pressed(key) {
            editor.generate(level);
        }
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
            draw_rectangle(
                layout.origin_x + x as f32 * layout.cell,
                layout.origin_y + y as f32 * layout.cell,
                layout.cell,
                layout.cell,
                color,
            );
        }
    }

    // Grid lines last so they stay visible over both kinds of cell.
    for x in 0..=maze.width {
        let px = layout.origin_x + x as f32 * layout.cell;
        draw_line(
            px,
            layout.origin_y,
            px,
            layout.origin_y + height * layout.cell,
            1.0,
            GRID_COLOR,
        );
    }
    for y in 0..=maze.height {
        let py = layout.origin_y + y as f32 * layout.cell;
        draw_line(
            layout.origin_x,
            py,
            layout.origin_x + width * layout.cell,
            py,
            1.0,
            GRID_COLOR,
        );
    }

    if let Some((x, y)) = hovered {
        draw_rectangle_lines(
            layout.origin_x + x as f32 * layout.cell,
            layout.origin_y + y as f32 * layout.cell,
            layout.cell,
            layout.cell,
            2.0,
            KEY_COLOR,
        );
    }
}

fn draw_panel() {
    let left = screen_width() - PANEL_WIDTH;
    let height = screen_height() - STATUS_HEIGHT;
    draw_rectangle(left, 0.0, PANEL_WIDTH, height, PANEL_COLOR);
    draw_text("MAZE EDITOR", left + 16.0, 36.0, 28.0, WHITE);

    let mut y = 76.0;
    for &(key, action) in CONTROLS {
        draw_text(key, left + 16.0, y, 20.0, KEY_COLOR);
        draw_text(action, left + 16.0, y + 20.0, 19.0, LIGHTGRAY);
        y += 46.0;
    }

    // Legend: which shade is which.
    draw_rectangle(left + 16.0, y, 22.0, 22.0, WALL_COLOR);
    draw_text("wall", left + 48.0, y + 17.0, 20.0, LIGHTGRAY);
    draw_rectangle(left + 16.0, y + 30.0, 22.0, 22.0, FLOOR_COLOR);
    draw_rectangle_lines(left + 16.0, y + 30.0, 22.0, 22.0, 1.0, GRID_COLOR);
    draw_text("floor", left + 48.0, y + 47.0, 20.0, LIGHTGRAY);
}

fn draw_status(editor: &Editor, stats: &Stats) {
    let top = screen_height() - STATUS_HEIGHT;
    draw_rectangle(
        0.0,
        top,
        screen_width(),
        STATUS_HEIGHT,
        Color::new(0.0, 0.0, 0.0, 0.8),
    );

    let line = format!(
        "file: {}    grid: {}x{}    open: {}    dead ends: {}    ",
        editor.path, editor.maze.width, editor.maze.height, stats.open, stats.dead_ends
    );
    draw_text(&line, 12.0, top + 24.0, 20.0, LIGHTGRAY);

    // Validity is what decides whether saving will be allowed.
    let (verdict, color) = if stats.open == 0 {
        ("INVALID - no open cell", RED)
    } else if !stats.connected {
        ("INVALID - unreachable areas", RED)
    } else {
        ("VALID", GREEN)
    };
    let used = measure_text(&line, None, 20, 1.0).width;
    draw_text(verdict, 12.0 + used, top + 24.0, 20.0, color);

    if let Some(message) = &editor.message {
        draw_text(&message.text, 12.0, top + 48.0, 20.0, message.color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
