//! The General tab: mouse, video, sound and looks.

use macroquad::math::Rect;

use super::ui::{row_label, text, Ui, DIM};
use super::{skin_name, CROSSHAIR_COLORS};
use crate::client::display;
use crate::client::settings::{Settings, CHARACTER_SKINS, FPS_CAPS};

pub const ROW_H: f32 = 36.0;
pub const ROWS: usize = 15;

fn percent(value: f32) -> String {
    format!("{:.0}%", value * 100.0)
}

/// Lay out the rows from `top` (already scrolled) across `x..x+w`.
/// Returns true when a setting changed.
pub fn page(ui: &mut Ui, settings: &mut Settings, x: f32, top: f32, w: f32) -> bool {
    let mut changed = false;
    let mut row = 0;
    let mut next = || {
        let r = Rect::new(x, top + row as f32 * ROW_H, w, ROW_H - 4.0);
        row += 1;
        (r, row - 1)
    };

    let (r, i) = next();
    changed |= ui.slider_row(r, i, "Mouse sensitivity", &mut settings.sensitivity, (0.1, 5.0), 0.05, true, |v| {
        format!("{v:.2}")
    });
    let (r, i) = next();
    changed |= ui.toggle_row(r, i, "Invert mouse Y", &mut settings.invert_y);
    let (r, i) = next();
    changed |= ui.slider_row(r, i, "Field of view", &mut settings.fov, (50.0, 110.0), 1.0, true, |v| {
        format!("{v:.0} deg")
    });

    let (r, i) = next();
    let caps: Vec<String> = FPS_CAPS
        .iter()
        .map(|&c| if c == 0 { "unlimited".to_string() } else { format!("{c} fps") })
        .collect();
    let mut cap = FPS_CAPS.iter().position(|&c| c == settings.fps_cap).unwrap_or(1);
    if ui.cycler_row(r, i, "Frame rate cap", &caps, &mut cap) {
        settings.fps_cap = FPS_CAPS[cap];
        changed = true;
    }
    let (r, i) = next();
    let modes: Vec<String> = display::MODES.iter().map(|m| m.to_string()).collect();
    let mut mode = display::index_of(settings);
    if ui.cycler_row(r, i, "Display (F11)", &modes, &mut mode) {
        settings.fullscreen = mode == 1;
        display::apply(settings);
        changed = true;
    }
    let (r, i) = next();
    changed |= ui.toggle_row(r, i, "VSync (next start)", &mut settings.vsync);
    let (r, i) = next();
    changed |= ui.slider_row(r, i, "Master volume", &mut settings.master_volume, (0.0, 1.0), 0.05, true, percent);
    let (r, i) = next();
    changed |= ui.slider_row(r, i, "Effects volume", &mut settings.sfx_volume, (0.0, 1.0), 0.05, true, percent);
    let (r, i) = next();
    changed |= ui.slider_row(r, i, "Music volume", &mut settings.music_volume, (0.0, 1.0), 0.05, true, percent);
    let (r, i) = next();
    changed |= ui.toggle_row(r, i, "Show FPS and ping", &mut settings.show_fps);
    let (r, i) = next();
    changed |= ui.toggle_row(r, i, "Network graph", &mut settings.show_net_graph);

    let (r, i) = next();
    let names: Vec<String> = CROSSHAIR_COLORS.iter().map(|(_, n)| n.to_string()).collect();
    let mut color = CROSSHAIR_COLORS
        .iter()
        .position(|(c, _)| *c == settings.crosshair_color)
        .unwrap_or(0);
    if ui.cycler_row(r, i, "Crosshair colour", &names, &mut color) {
        settings.crosshair_color = CROSSHAIR_COLORS[color].0;
        changed = true;
    }
    let (r, i) = next();
    let skins: Vec<String> = (0..=CHARACTER_SKINS).map(skin_name).collect();
    let mut skin = settings.skin as usize;
    if ui.cycler_row(r, i, "Character (next join)", &skins, &mut skin) {
        settings.skin = skin as u8;
        changed = true;
    }
    let (r, i) = next();
    changed |= ui.toggle_row(r, i, "1974 vector look", &mut settings.classic_render);

    // Not focusable: the name is typed at login.
    let (r, _) = next();
    if ui.visible(&r) {
        row_label(r, "Player name (next join)", true);
        let shown = if settings.name.is_empty() { "(asked at login)" } else { settings.name.as_str() };
        text(shown, r.x + r.w * 0.5, r.y + r.h / 2.0 + 7.0, 21.0, DIM);
    }
    changed
}
