//! Menus: the pause menu over a running game, the settings screen, and the
//! main menu of the graphical launcher.
//!
//! Immediate-mode: each frame the menu is drawn and its widgets answer "was I
//! clicked / dragged?" in the same call. There is no retained widget tree to
//! keep in sync with the settings, so a setting changed anywhere else simply
//! shows up next frame.

use macroquad::prelude::*;

use super::settings::{Settings, CHARACTER_SKINS, FPS_CAPS};

const PANEL: Color = Color::new(0.06, 0.07, 0.10, 0.94);
const EDGE: Color = Color::new(0.30, 0.85, 0.55, 0.9);
const TEXT: Color = Color::new(0.92, 0.94, 0.97, 1.0);
const DIM: Color = Color::new(0.58, 0.62, 0.70, 1.0);
const HOVER: Color = Color::new(0.30, 0.85, 0.55, 0.18);
const FILL: Color = Color::new(0.30, 0.85, 0.55, 1.0);

/// Crosshair colours offered in the settings, as 0xRRGGBB.
pub const CROSSHAIR_COLORS: [(u32, &str); 6] = [
    (0x00ff_ffff, "white"),
    (0x0033_ff66, "green"),
    (0x0000_e5ff, "cyan"),
    (0x00ff_e04d, "yellow"),
    (0x00ff_4d9a, "pink"),
    (0x00ff_3b3b, "red"),
];

/// What the player chose in a menu this frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuAction {
    Resume,
    Disconnect,
    /// Something in `Settings` changed and has been saved.
    SettingsChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Settings,
}

/// The menu over a running game (Escape). The game keeps running underneath -
/// it is multiplayer, nothing can pause the others.
pub struct PauseMenu {
    open: bool,
    page: Page,
    /// The slider being dragged, by row index, so a drag that leaves the bar
    /// keeps adjusting it.
    dragging: Option<usize>,
}

impl Default for PauseMenu {
    fn default() -> Self {
        PauseMenu::new()
    }
}

impl PauseMenu {
    pub fn new() -> PauseMenu {
        PauseMenu {
            open: false,
            page: Page::Main,
            dragging: None,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self) {
        self.open = true;
        self.page = Page::Main;
    }

    pub fn close(&mut self) {
        self.open = false;
        self.dragging = None;
    }

    /// Draw the menu and handle its clicks. Escape backs out one level.
    pub fn frame(&mut self, settings: &mut Settings) -> Option<MenuAction> {
        if !self.open {
            return None;
        }
        draw_rectangle(0.0, 0.0, screen_width(), screen_height(), Color::new(0.0, 0.0, 0.0, 0.55));

        if is_key_pressed(KeyCode::Escape) {
            if self.page == Page::Settings {
                self.page = Page::Main;
                return None;
            }
            self.close();
            return Some(MenuAction::Resume);
        }

        match self.page {
            Page::Main => {
                let choice = button_column("PAUSED", &["Resume", "Settings", "Disconnect"]);
                match choice {
                    Some(0) => {
                        self.close();
                        Some(MenuAction::Resume)
                    }
                    Some(1) => {
                        self.page = Page::Settings;
                        None
                    }
                    Some(2) => Some(MenuAction::Disconnect),
                    _ => None,
                }
            }
            Page::Settings => match settings_page(settings, &mut self.dragging) {
                SettingsOutcome::Back => {
                    self.page = Page::Main;
                    None
                }
                SettingsOutcome::Changed => Some(MenuAction::SettingsChanged),
                SettingsOutcome::Nothing => None,
            },
        }
    }
}

// ------------------------------------------------------------- main menu

/// What the player picked on the main menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MainChoice {
    Online,
    Practice,
    Settings,
    Quit,
}

/// The title screen of the graphical launcher, one frame at a time.
pub fn main_menu_frame(time: f32) -> Option<MainChoice> {
    clear_background(Color::new(0.03, 0.035, 0.05, 1.0));
    draw_backdrop(time);

    let title = "MAZE WARS";
    let size = (screen_height() * 0.12).clamp(48.0, 110.0);
    let measured = measure_text(title, None, size as u16, 1.0);
    let pulse = 0.85 + 0.15 * (time * 2.0).sin();
    draw_text(
        title,
        (screen_width() - measured.width) / 2.0,
        screen_height() * 0.24,
        size,
        Color::new(0.30 * pulse, 0.95 * pulse, 0.55 * pulse, 1.0),
    );
    let tagline = "a 1974 classic, rebuilt";
    let tm = measure_text(tagline, None, 22, 1.0);
    draw_text(
        tagline,
        (screen_width() - tm.width) / 2.0,
        screen_height() * 0.24 + 34.0,
        22.0,
        DIM,
    );

    let choice = buttons_at(
        screen_height() * 0.42,
        &["Play online", "Practice vs bots", "Settings", "Quit"],
    );
    let hint = "Esc quits   ·   everything is also available from the console client";
    let hm = measure_text(hint, None, 16, 1.0);
    draw_text(hint, (screen_width() - hm.width) / 2.0, screen_height() - 24.0, 16.0, DIM);

    if is_key_pressed(KeyCode::Escape) {
        return Some(MainChoice::Quit);
    }
    match choice {
        Some(0) => Some(MainChoice::Online),
        Some(1) => Some(MainChoice::Practice),
        Some(2) => Some(MainChoice::Settings),
        Some(3) => Some(MainChoice::Quit),
        _ => None,
    }
}

/// A slowly drifting maze silhouette behind the title.
fn draw_backdrop(time: f32) {
    let cell = 36.0;
    let offset = (time * 6.0) % cell;
    let cols = (screen_width() / cell) as i32 + 2;
    let rows = (screen_height() / cell) as i32 + 2;
    for y in 0..rows {
        for x in 0..cols {
            // A cheap deterministic pattern standing in for a maze.
            if (x * 7 + y * 13 + (x * y) % 5) % 5 < 2 {
                draw_rectangle(
                    x as f32 * cell - offset,
                    y as f32 * cell - offset,
                    cell - 5.0,
                    cell - 5.0,
                    Color::new(0.06, 0.08, 0.10, 1.0),
                );
            }
        }
    }
}

/// The settings screen on its own (for the main menu). Returns true on Back.
pub fn settings_screen_frame(settings: &mut Settings, dragging: &mut Option<usize>) -> bool {
    clear_background(Color::new(0.03, 0.035, 0.05, 1.0));
    matches!(settings_page(settings, dragging), SettingsOutcome::Back) || is_key_pressed(KeyCode::Escape)
}

// --------------------------------------------------------------- widgets

enum SettingsOutcome {
    Back,
    Changed,
    Nothing,
}

/// The settings page. Every change is saved on the spot.
fn settings_page(settings: &mut Settings, dragging: &mut Option<usize>) -> SettingsOutcome {
    let width = (screen_width() * 0.62).clamp(520.0, 760.0);
    let row_h = 38.0;
    let rows = 14;
    let height = 90.0 + rows as f32 * row_h + 60.0;
    let left = (screen_width() - width) / 2.0;
    let top = ((screen_height() - height) / 2.0).max(10.0);
    panel(left, top, width, height);
    draw_text("SETTINGS", left + 24.0, top + 44.0, 32.0, FILL);
    draw_text("saved as you change them", left + width - 250.0, top + 44.0, 18.0, DIM);

    if !is_mouse_button_down(MouseButton::Left) {
        *dragging = None;
    }
    let mut changed = false;
    let mut row = 0usize;
    let mut y = top + 80.0;
    let label_x = left + 24.0;
    let control_x = left + width * 0.46;
    let control_w = width * 0.46;

    let mut next_row = |label: &str| {
        let ry = y;
        draw_text(label, label_x, ry + 25.0, 22.0, TEXT);
        y += row_h;
        row += 1;
        (ry, row - 1)
    };

    let (ry, i) = next_row("Mouse sensitivity");
    changed |= slider(control_x, ry, control_w, &mut settings.sensitivity, 0.1, 5.0, i, dragging, |v| format!("{v:.2}"));
    let (ry, _) = next_row("Invert mouse Y");
    changed |= toggle(control_x, ry, &mut settings.invert_y);
    let (ry, i) = next_row("Field of view");
    changed |= slider(control_x, ry, control_w, &mut settings.fov, 50.0, 110.0, i, dragging, |v| format!("{v:.0} deg"));
    let (ry, _) = next_row("Frame rate cap");
    let caps: Vec<String> = FPS_CAPS
        .iter()
        .map(|&c| if c == 0 { "unlimited".to_string() } else { format!("{c} fps") })
        .collect();
    let mut cap_index = FPS_CAPS.iter().position(|&c| c == settings.fps_cap).unwrap_or(1);
    if cycler(control_x, ry, control_w, &caps, &mut cap_index) {
        settings.fps_cap = FPS_CAPS[cap_index];
        changed = true;
    }
    let (ry, _) = next_row("VSync (next start)");
    changed |= toggle(control_x, ry, &mut settings.vsync);
    let (ry, i) = next_row("Master volume");
    changed |= slider(control_x, ry, control_w, &mut settings.master_volume, 0.0, 1.0, i, dragging, percent);
    let (ry, i) = next_row("Effects volume");
    changed |= slider(control_x, ry, control_w, &mut settings.sfx_volume, 0.0, 1.0, i, dragging, percent);
    let (ry, i) = next_row("Music volume");
    changed |= slider(control_x, ry, control_w, &mut settings.music_volume, 0.0, 1.0, i, dragging, percent);
    let (ry, _) = next_row("Show FPS and ping");
    changed |= toggle(control_x, ry, &mut settings.show_fps);
    let (ry, _) = next_row("Crosshair colour");
    let names: Vec<String> = CROSSHAIR_COLORS.iter().map(|(_, n)| n.to_string()).collect();
    let mut color_index = CROSSHAIR_COLORS
        .iter()
        .position(|(c, _)| *c == settings.crosshair_color)
        .unwrap_or(0);
    if cycler(control_x, ry, control_w, &names, &mut color_index) {
        settings.crosshair_color = CROSSHAIR_COLORS[color_index].0;
        changed = true;
    }
    let (ry, _) = next_row("Character (next join)");
    let skins: Vec<String> = (0..=CHARACTER_SKINS).map(skin_name).collect();
    let mut skin = settings.skin as usize;
    if cycler(control_x, ry, control_w, &skins, &mut skin) {
        settings.skin = skin as u8;
        changed = true;
    }
    let (ry, _) = next_row("1974 vector look (F1)");
    changed |= toggle(control_x, ry, &mut settings.classic_render);
    let (ry, _) = next_row("Player name (next join)");
    let shown = if settings.name.is_empty() { "(asked at login)" } else { settings.name.as_str() };
    draw_text(shown, control_x, ry + 25.0, 22.0, DIM);
    let _ = next_row("");

    let back_y = top + height - 54.0;
    let back = button(left + width / 2.0 - 90.0, back_y, 180.0, 40.0, "Back");

    if changed {
        settings.save();
    }
    if back {
        SettingsOutcome::Back
    } else if changed {
        SettingsOutcome::Changed
    } else {
        SettingsOutcome::Nothing
    }
}

pub fn skin_name(skin: u8) -> String {
    if skin == 0 {
        "Classic eyeball".to_string()
    } else {
        format!("Character {}", (b'A' + skin - 1) as char)
    }
}

fn percent(value: f32) -> String {
    format!("{:.0}%", value * 100.0)
}

fn panel(x: f32, y: f32, w: f32, h: f32) {
    draw_rectangle(x, y, w, h, PANEL);
    draw_rectangle_lines(x, y, w, h, 2.0, EDGE);
}

fn hovered(x: f32, y: f32, w: f32, h: f32) -> bool {
    let (mx, my) = mouse_position();
    mx >= x && mx <= x + w && my >= y && my <= y + h
}

/// A button; true on the frame it is clicked.
fn button(x: f32, y: f32, w: f32, h: f32, label: &str) -> bool {
    let over = hovered(x, y, w, h);
    draw_rectangle(x, y, w, h, if over { HOVER } else { Color::new(0.0, 0.0, 0.0, 0.35) });
    draw_rectangle_lines(x, y, w, h, 1.5, if over { FILL } else { DIM });
    let size = 24.0;
    let m = measure_text(label, None, size as u16, 1.0);
    draw_text(label, x + (w - m.width) / 2.0, y + h / 2.0 + m.offset_y / 2.0, size, TEXT);
    over && is_mouse_button_pressed(MouseButton::Left)
}

/// A titled panel of stacked buttons; the index clicked, if any.
fn button_column(title: &str, labels: &[&str]) -> Option<usize> {
    let w = 320.0;
    let h = 90.0 + labels.len() as f32 * 56.0 + 10.0;
    let x = (screen_width() - w) / 2.0;
    let y = (screen_height() - h) / 2.0;
    panel(x, y, w, h);
    let m = measure_text(title, None, 34, 1.0);
    draw_text(title, x + (w - m.width) / 2.0, y + 50.0, 34.0, FILL);
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        if button(x + 30.0, y + 80.0 + i as f32 * 56.0, w - 60.0, 44.0, label) {
            clicked = Some(i);
        }
    }
    clicked
}

/// Stacked buttons centred horizontally from `top`, no panel.
fn buttons_at(top: f32, labels: &[&str]) -> Option<usize> {
    let w = 340.0;
    let x = (screen_width() - w) / 2.0;
    let mut clicked = None;
    for (i, label) in labels.iter().enumerate() {
        if button(x, top + i as f32 * 60.0, w, 48.0, label) {
            clicked = Some(i);
        }
    }
    clicked
}

fn toggle(x: f32, y: f32, value: &mut bool) -> bool {
    let (w, h) = (54.0, 26.0);
    let top = y + 6.0;
    let over = hovered(x, top, w, h);
    draw_rectangle(x, top, w, h, if *value { Color::new(0.30, 0.85, 0.55, 0.35) } else { Color::new(0.0, 0.0, 0.0, 0.4) });
    draw_rectangle_lines(x, top, w, h, 1.5, if over { FILL } else { DIM });
    let knob_x = if *value { x + w - h + 3.0 } else { x + 3.0 };
    draw_rectangle(knob_x, top + 3.0, h - 6.0, h - 6.0, if *value { FILL } else { DIM });
    draw_text(if *value { "on" } else { "off" }, x + w + 12.0, y + 25.0, 20.0, DIM);
    if over && is_mouse_button_pressed(MouseButton::Left) {
        *value = !*value;
        return true;
    }
    false
}

/// `< value >`: clicking either arrow steps through `options`, wrapping.
fn cycler(x: f32, y: f32, w: f32, options: &[String], index: &mut usize) -> bool {
    let h = 30.0;
    let top = y + 4.0;
    let arrow = 30.0;
    let left_hit = button(x, top, arrow, h, "<");
    let right_hit = button(x + w - arrow, top, arrow, h, ">");
    let label = options.get(*index).map(String::as_str).unwrap_or("?");
    let m = measure_text(label, None, 22, 1.0);
    draw_text(label, x + (w - m.width) / 2.0, y + 25.0, 22.0, TEXT);
    if options.is_empty() {
        return false;
    }
    if left_hit {
        *index = (*index + options.len() - 1) % options.len();
        return true;
    }
    if right_hit {
        *index = (*index + 1) % options.len();
        return true;
    }
    false
}

#[allow(clippy::too_many_arguments)]
fn slider(
    x: f32,
    y: f32,
    w: f32,
    value: &mut f32,
    low: f32,
    high: f32,
    id: usize,
    dragging: &mut Option<usize>,
    label: impl Fn(f32) -> String,
) -> bool {
    let bar_w = w - 90.0;
    let bar_y = y + 16.0;
    let bar_h = 8.0;
    let over = hovered(x - 6.0, bar_y - 10.0, bar_w + 12.0, bar_h + 20.0);
    if over && is_mouse_button_pressed(MouseButton::Left) {
        *dragging = Some(id);
    }
    let fraction = ((*value - low) / (high - low)).clamp(0.0, 1.0);
    draw_rectangle(x, bar_y, bar_w, bar_h, Color::new(0.0, 0.0, 0.0, 0.45));
    draw_rectangle(x, bar_y, bar_w * fraction, bar_h, FILL);
    draw_circle(x + bar_w * fraction, bar_y + bar_h / 2.0, if over { 10.0 } else { 8.0 }, TEXT);
    draw_text(label(*value), x + bar_w + 14.0, y + 25.0, 20.0, DIM);

    if *dragging == Some(id) {
        let (mx, _) = mouse_position();
        let new = low + (high - low) * ((mx - x) / bar_w).clamp(0.0, 1.0);
        if (new - *value).abs() > f32::EPSILON {
            *value = new;
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skins_are_named_from_the_classic_eyeball_through_the_letters() {
        assert_eq!(skin_name(0), "Classic eyeball");
        assert_eq!(skin_name(1), "Character A");
        assert_eq!(skin_name(CHARACTER_SKINS), "Character R");
    }

    #[test]
    fn the_default_crosshair_colour_is_one_the_menu_offers() {
        let default = Settings::default().crosshair_color;
        assert!(CROSSHAIR_COLORS.iter().any(|(c, _)| *c == default));
    }
}
