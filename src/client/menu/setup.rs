//! Setting up a match to play against bots, or to host: pick the map (with a
//! live preview of its layout), the look, the mode, the bots and the limits.

use macroquad::prelude::*;

use super::nav::{self, Nav};
use super::ui::{hints, pad_toast, panel, row_frame, row_label, text, text_centered, Ui, DIM, FAINT, FILL, TEXT};
use crate::client::practice::{map_catalogue, Hosting, MapChoice, MatchSetup};
use crate::client::settings::Settings;
use crate::game::map::{PickupKind, ALL_THEMES};
use crate::game::{GameMode, Map, Theme};
use crate::protocol::DEFAULT_PORT;
use crate::server::BotSkill;

const MODES: [GameMode; 3] = [GameMode::Deathmatch, GameMode::TeamDeathmatch, GameMode::LastManStanding];
const SKILLS: [BotSkill; 3] = [BotSkill::Easy, BotSkill::Normal, BotSkill::Hard];
const FRAG_LIMITS: [Option<u32>; 8] = [None, Some(5), Some(10), Some(15), Some(20), Some(25), Some(30), Some(50)];
const TIME_LIMITS: [u32; 7] = [3, 5, 10, 15, 20, 30, 60];
const WARMUPS: [u32; 5] = [15, 30, 45, 60, 90];
const MAX_BOTS: u32 = 15;
const NAME_MAX: usize = 16;

const ROW_H: f32 = 40.0;

/// What the player decided on this screen.
#[derive(Debug, Clone, PartialEq)]
pub enum SetupOutcome {
    Start(MatchSetup),
    Back,
}

pub struct SetupScreen {
    ui: Ui,
    hosting: Hosting,
    maps: Vec<MapChoice>,
    map_index: usize,
    setup: MatchSetup,
    /// The map as the preview shows it, rebuilt when the choice changes.
    preview: Option<(usize, u64, Result<Map, String>)>,
    /// Where others join a hosted game, worked out once.
    lan_address: Option<String>,
}

impl SetupScreen {
    /// Start from the last match set up, so "play again" is one press.
    pub fn new(settings: &Settings, hosting: Hosting) -> SetupScreen {
        let maps = map_catalogue();
        let setup = settings.last_match.clone();
        let map_index = maps.iter().position(|m| *m == setup.map).unwrap_or(0);
        SetupScreen {
            ui: Ui::new(),
            hosting,
            lan_address: (hosting == Hosting::Public)
                .then(|| crate::client::practice::lan_address().map(|ip| format!("{ip}:{DEFAULT_PORT}")))
                .flatten(),
            maps,
            map_index,
            setup,
            preview: None,
        }
    }

    /// One frame. `Start` hands back the finished setup (also saved as the
    /// new default, with the player name).
    pub fn frame(&mut self, settings: &mut Settings) -> Option<SetupOutcome> {
        clear_background(Color::new(0.03, 0.035, 0.05, 1.0));
        let nav = nav::read();
        if nav.back {
            return Some(SetupOutcome::Back);
        }
        self.ui.begin(&nav);

        let w = (screen_width() - 32.0).min(1080.0);
        let h = (screen_height() - 32.0).min(640.0);
        let x = (screen_width() - w) / 2.0;
        let y = ((screen_height() - h) / 2.0).max(8.0);
        panel(x, y, w, h);
        let title = match self.hosting {
            Hosting::Private => "PLAY VS BOTS",
            Hosting::Public => "HOST A GAME",
        };
        text(title, x + 28.0, y + 48.0, 38.0, FILL);

        // Left: the options. Right: the map preview.
        let left_w = (w * 0.56).min(560.0);
        let rows_x = x + 24.0;
        let rows_top = y + 76.0;
        let mut row = 0;
        let mut next = || {
            let r = Rect::new(rows_x, rows_top + row as f32 * ROW_H, left_w, ROW_H - 4.0);
            row += 1;
            (r, row - 1)
        };

        // Map.
        let labels: Vec<String> = self.maps.iter().map(MapChoice::label).collect();
        let (r, i) = next();
        if self.ui.cycler_row(r, i, "Map", &labels, &mut self.map_index) {
            self.setup.map = self.maps[self.map_index].clone();
        }
        // Theme.
        let themes: Vec<String> = std::iter::once("Map's own".to_string())
            .chain(ALL_THEMES.iter().map(|t| capitalise(t.code())))
            .collect();
        let mut theme = self.setup.theme.map_or(0, |t| ALL_THEMES.iter().position(|a| *a == t).unwrap_or(0) + 1);
        let (r, i) = next();
        if self.ui.cycler_row(r, i, "Look", &themes, &mut theme) {
            self.setup.theme = theme.checked_sub(1).map(|t| ALL_THEMES[t]);
        }
        // Mode.
        let modes: Vec<String> = MODES.iter().map(|m| m.title().to_string()).collect();
        let mut mode = MODES.iter().position(|m| *m == self.setup.mode).unwrap_or(0);
        let (r, i) = next();
        if self.ui.cycler_row(r, i, "Mode", &modes, &mut mode) {
            self.setup.mode = MODES[mode];
        }
        // Bots.
        let bots: Vec<String> = (0..=MAX_BOTS)
            .map(|n| match n {
                0 => "None".to_string(),
                1 => "1 bot".to_string(),
                n => format!("{n} bots"),
            })
            .collect();
        let mut count = self.setup.bots.min(MAX_BOTS) as usize;
        let (r, i) = next();
        if self.ui.cycler_row(r, i, "Bots", &bots, &mut count) {
            self.setup.bots = count as u32;
        }
        let skills: Vec<String> = SKILLS.iter().map(|s| capitalise(s.code())).collect();
        let mut skill = SKILLS.iter().position(|s| *s == self.setup.skill).unwrap_or(1);
        let (r, i) = next();
        if self.ui.cycler_row(r, i, "Bot skill", &skills, &mut skill) {
            self.setup.skill = SKILLS[skill];
        }
        // Limits.
        let default_frags = if self.setup.mode == GameMode::LastManStanding { "5 rounds" } else { "25 frags" };
        let frags: Vec<String> = FRAG_LIMITS
            .iter()
            .map(|f| match f {
                None => format!("Default ({default_frags})"),
                Some(n) if self.setup.mode == GameMode::LastManStanding => format!("{n} rounds"),
                Some(n) => format!("{n} frags"),
            })
            .collect();
        let mut frag = FRAG_LIMITS.iter().position(|f| *f == self.setup.frag_limit).unwrap_or(0);
        let (r, i) = next();
        if self.ui.cycler_row(r, i, "Score to win", &frags, &mut frag) {
            self.setup.frag_limit = FRAG_LIMITS[frag];
        }
        let times: Vec<String> = TIME_LIMITS.iter().map(|m| format!("{m} minutes")).collect();
        let mut time = TIME_LIMITS
            .iter()
            .position(|m| *m == self.setup.time_limit_minutes)
            .unwrap_or(2);
        let (r, i) = next();
        if self.ui.cycler_row(r, i, "Time limit", &times, &mut time) {
            self.setup.time_limit_minutes = TIME_LIMITS[time];
        }
        let warmups: Vec<String> = WARMUPS.iter().map(|s| format!("{s} seconds")).collect();
        let mut warmup = WARMUPS
            .iter()
            .position(|s| *s == self.setup.warmup_seconds)
            .unwrap_or(1);
        let (r, i) = next();
        if self.ui.cycler_row(r, i, "Warmup", &warmups, &mut warmup) {
            self.setup.warmup_seconds = WARMUPS[warmup];
        }
        // Name.
        let (r, i) = next();
        name_row(&mut self.ui, r, i, &nav, &mut settings.name);

        // Buttons.
        let buttons_y = y + h - 70.0;
        let bw = 160.0;
        let mut start = false;
        if self.ui.button(Rect::new(rows_x, buttons_y, bw, 46.0), 20, 0, "Back") {
            self.ui.end();
            return Some(SetupOutcome::Back);
        }
        if self.setup.map.is_arena() && self.ui.button(Rect::new(rows_x + bw + 16.0, buttons_y, bw, 46.0), 20, 1, "New layout") {
            self.setup.seed = new_seed();
        }
        let start_label = match self.hosting {
            Hosting::Private => "Start",
            Hosting::Public => "Host",
        };
        if self.ui.button(Rect::new(rows_x + 2.0 * (bw + 16.0), buttons_y, bw + 40.0, 46.0), 20, 2, start_label) {
            start = true;
        }
        self.ui.end();

        // The preview.
        let px = x + left_w + 56.0;
        let pw = x + w - 28.0 - px;
        let ph = buttons_y - 24.0 - (y + 76.0);
        if pw > 120.0 {
            self.draw_preview(Rect::new(px, y + 76.0, pw, ph));
        }

        hints(
            y + h - 10.0,
            nav.device,
            &[("D-pad", "Arrows", "choose"), ("A", "Enter", "select"), ("B", "Esc", "back")],
        );
        pad_toast();

        if start {
            if settings.name.trim().is_empty() {
                settings.name = "player".into();
            }
            settings.last_match = self.setup.clone();
            settings.save();
            return Some(SetupOutcome::Start(self.setup.clone()));
        }
        None
    }

    fn draw_preview(&mut self, area: Rect) {
        let key = (self.map_index, self.setup.seed);
        if self.preview.as_ref().is_none_or(|(i, s, _)| (*i, *s) != key) {
            let built = self.setup.map.build(self.setup.seed);
            self.preview = Some((key.0, key.1, built));
        }
        let Some((_, _, built)) = &self.preview else {
            return;
        };
        draw_rectangle(area.x, area.y, area.w, area.h, Color::new(0.0, 0.0, 0.0, 0.35));
        let map = match built {
            Ok(map) => map,
            Err(error) => {
                text_centered("cannot load this map", area.x + area.w / 2.0, area.y + area.h / 2.0, 22.0, DIM);
                text_centered(error, area.x + area.w / 2.0, area.y + area.h / 2.0 + 26.0, 16.0, FAINT);
                return;
            }
        };
        let theme = self.setup.theme.unwrap_or(match self.setup.map {
            // The arena preview is built plain; the server uses facility too.
            MapChoice::Arena(_) => Theme::Facility,
            _ => map.theme,
        });
        let (wall, floor) = theme_colours(theme);

        let (cols, rows) = (map.maze.width as f32, map.maze.height as f32);
        let info_h = 58.0;
        let cell = ((area.w - 20.0) / cols).min((area.h - 20.0 - info_h) / rows).floor().max(2.0);
        let gx = area.x + (area.w - cell * cols) / 2.0;
        let gy = area.y + 10.0;
        for cy in 0..map.maze.height {
            for cx in 0..map.maze.width {
                let color = if map.maze.is_wall(cx as i32, cy as i32) { wall } else { floor };
                draw_rectangle(gx + cx as f32 * cell, gy + cy as f32 * cell, cell, cell, color);
            }
        }
        let dot = (cell * 0.32).max(2.0);
        for pickup in &map.pickups {
            let (px, py) = pickup.position();
            draw_circle(gx + px * cell, gy + py * cell, dot, pickup_colour(pickup.kind));
        }
        for (sx, sy) in &map.spawns {
            draw_circle_lines(gx + sx * cell, gy + sy * cell, dot + 1.0, 1.5, TEXT);
        }

        let info_y = gy + rows * cell + 24.0;
        let name = self.setup.map.label();
        text_centered(&name, area.x + area.w / 2.0, info_y, 24.0, TEXT);
        let detail = format!(
            "{} x {}  ·  {} spawns  ·  {} pickups  ·  {}",
            map.maze.width,
            map.maze.height,
            map.spawns.len(),
            map.pickups.len(),
            capitalise(theme.code())
        );
        text_centered(&detail, area.x + area.w / 2.0, info_y + 22.0, 17.0, DIM);
        if self.hosting == Hosting::Public {
            let join = match &self.lan_address {
                Some(address) => format!("Friends join at {address} (or from the LAN list)"),
                None => format!("Friends join at this machine's address, port {DEFAULT_PORT}"),
            };
            text_centered(&join, area.x + area.w / 2.0, info_y + 44.0, 17.0, FILL);
        }
    }
}

/// A text entry row for the player name: type while it has the focus.
fn name_row(ui: &mut Ui, rect: Rect, row: i32, nav: &Nav, name: &mut String) {
    let item = ui.item(rect, row, 0, true, false);
    if item.focused {
        while let Some(c) = get_char_pressed() {
            // The protocol turns these into underscores anyway; show that.
            let c = if matches!(c, ' ' | ':' | ';') { '_' } else { c };
            if !c.is_control() && name.chars().count() < NAME_MAX {
                name.push(c);
            }
        }
        if nav.clear {
            name.pop();
        }
    }
    if !item.visible {
        return;
    }
    row_frame(rect, &item, true);
    row_label(rect, "Your name", true);
    let x = rect.x + rect.w * 0.5;
    let shown = if name.is_empty() && !item.focused { "player" } else { name.as_str() };
    let color = if name.is_empty() { FAINT } else { TEXT };
    text(shown, x + 8.0, rect.y + rect.h / 2.0 + 7.0, 21.0, color);
    if item.focused && (get_time() * 2.0) as i64 % 2 == 0 {
        let w = measure_text(name, None, 21, 1.0).width;
        draw_rectangle(x + 10.0 + w, rect.y + 8.0, 2.0, rect.h - 16.0, FILL);
    }
    if item.focused {
        text("type to edit", rect.x + rect.w - 96.0, rect.y + rect.h / 2.0 + 6.0, 15.0, FAINT);
    }
}

fn theme_colours(theme: Theme) -> (Color, Color) {
    match theme {
        Theme::Classic => (Color::new(0.10, 0.45, 0.20, 1.0), Color::new(0.02, 0.05, 0.03, 1.0)),
        Theme::Facility => (Color::new(0.42, 0.45, 0.50, 1.0), Color::new(0.13, 0.14, 0.16, 1.0)),
        Theme::Dungeon => (Color::new(0.40, 0.32, 0.24, 1.0), Color::new(0.10, 0.08, 0.07, 1.0)),
        Theme::Neon => (Color::new(0.30, 0.20, 0.55, 1.0), Color::new(0.04, 0.03, 0.09, 1.0)),
    }
}

fn pickup_colour(kind: PickupKind) -> Color {
    match kind {
        PickupKind::Health => Color::new(0.35, 0.90, 0.45, 1.0),
        PickupKind::MegaHealth => Color::new(0.35, 0.65, 1.0, 1.0),
        PickupKind::Armor => Color::new(1.0, 0.85, 0.30, 1.0),
        PickupKind::Ammo => Color::new(0.85, 0.85, 0.85, 1.0),
        PickupKind::Weapon(_) => Color::new(1.0, 0.50, 0.20, 1.0),
    }
}

fn capitalise(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// A fresh arena seed from the clock.
fn new_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(7, |d| d.as_nanos() as u64 % 1_000_000)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_setup_is_one_the_screen_can_show() {
        let setup = MatchSetup::default();
        assert!(map_catalogue().contains(&setup.map));
        assert!(MODES.contains(&setup.mode));
        assert!(SKILLS.contains(&setup.skill));
        assert!(FRAG_LIMITS.contains(&setup.frag_limit));
        assert!(TIME_LIMITS.contains(&setup.time_limit_minutes));
        assert!(WARMUPS.contains(&setup.warmup_seconds));
        assert!(setup.bots <= MAX_BOTS);
    }

    #[test]
    fn a_new_arena_seed_is_small_enough_to_read() {
        assert!(new_seed() < 1_000_000);
    }
}
