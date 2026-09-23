//! The crosshair area: reticle, hit and frag confirms, damage numbers,
//! damage direction arcs, and the screen-edge washes.

use std::f32::consts::{FRAC_PI_2, TAU};

use macroquad::prelude::*;

use super::model::*;
use super::style::*;
use super::Hud;
use crate::client::settings::Settings;
use crate::client::state::ClientState;
use crate::game::Weapon;

/// Below this the edges pulse red.
const LOW_HEALTH: i32 = 30;

impl Hud {
    pub(super) fn draw_washes(&self, ui: &Ui, state: &ClientState) {
        let health = state.my_snap.as_ref().map(|s| s.health).unwrap_or(100);
        let mut red = self.hurt_flash * 0.45;
        if state.me.alive && health < LOW_HEALTH && health > 0 {
            let severity = 1.0 - health as f32 / LOW_HEALTH as f32;
            // A heartbeat: faster and stronger the closer to death.
            let rate = 1.1 + severity * 1.2;
            let beat = (state.time * rate * TAU).sin() * 0.5 + 0.5;
            red = red.max(0.20 + severity * 0.2 + beat * (0.10 + severity * 0.18));
        }
        if !state.me.alive && state.my_snap.is_some() {
            red = red.max(0.5);
        }
        draw_vignette(&self.vignette, ui, Color::new(0.75, 0.02, 0.02, red.min(0.9)));
        if state.me.alive && state.me.protected {
            let shimmer = (state.time * 3.0).sin() * 0.5 + 0.5;
            draw_vignette(&self.vignette, ui, alpha(ACCENT, 0.10 + shimmer * 0.08));
        }
    }

    pub(super) fn draw_combat(&self, ui: &Ui, state: &ClientState, settings: &Settings) {
        let c = vec2(ui.cx, ui.cy);
        self.draw_arrows(ui, state, c);
        self.draw_crosshair(ui, state, settings, c);
        self.draw_marker(ui, c);
        self.draw_numbers(ui, c);
        self.draw_prompts(ui, state, c);
    }

    fn draw_crosshair(&self, ui: &Ui, state: &ClientState, settings: &Settings, c: Vec2) {
        let me = &state.me;
        let weapon = me.weapon;
        // The sights (or the scope) take over from the crosshair as they
        // come up; the reload ring below stays.
        let shown = crosshair_alpha(weapon.spec().scoped, me.aim);
        let color = hex_color(settings.crosshair_color);
        let color = alpha(color, color.a * shown);
        let o = ui.px(1.0).max(1.0);
        let thick = ui.px(2.0).max(1.5);
        let kick = fire_kick(me.since_fire) + me.recoil.clamp(0.0, 1.0) * 0.5;
        // The real cone at the real (zoomed) field of view.
        let fov = me.zoomed_fov(settings.fov.to_radians()).to_degrees();
        let cone = aimed_spread(weapon, me.aim) * pixels_per_radian(fov, ui.sh);

        let cross = |gap: f32, len: f32| {
            for (dx, dy) in [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
                let d = vec2(dx, dy);
                outlined_line(c + d * gap, c + d * (gap + len), thick, color, o);
            }
        };

        match weapon {
            _ if shown <= 0.004 => {}
            Weapon::Pistol => {
                let gap = cone.max(ui.px(4.0)) + kick * ui.px(7.0);
                cross(gap, ui.px(7.0));
                outlined_dot(c, ui.px(1.2), color, o);
            }
            Weapon::Smg => {
                let gap = cone.clamp(ui.px(6.0), ui.px(40.0)) + kick * ui.px(6.0);
                cross(gap, ui.px(9.0));
                outlined_dot(c, ui.px(1.2), color, o);
            }
            Weapon::Shotgun => {
                // The ring is the real pellet cone, so it tells the player
                // exactly what a shot will cover at this field of view.
                let r = cone.clamp(ui.px(18.0), ui.sh * 0.2) + kick * ui.px(10.0);
                outlined_ring(c, r, ui.px(1.5).max(1.0), alpha(color, 0.75), o);
                for (dx, dy) in [(0.0, -1.0), (1.0, 0.0), (0.0, 1.0), (-1.0, 0.0)] {
                    let d = vec2(dx, dy);
                    outlined_line(c + d * (r - ui.px(5.0)), c + d * (r + ui.px(5.0)), thick, color, o);
                }
                outlined_dot(c, ui.px(2.0), color, o);
            }
            Weapon::Railgun => {
                outlined_dot(c, ui.px(1.6), color, o);
                let r = ui.px(10.0) + kick * ui.px(8.0);
                outlined_ring(c, r, 1.0, alpha(color, 0.8), o);
            }
            Weapon::Rocket => {
                outlined_dot(c, ui.px(2.0), color, o);
                // Four corner brackets, a reticle that reads "launcher".
                let r = ui.px(13.0) + kick * ui.px(8.0);
                let arm = ui.px(5.0);
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                    let corner = c + vec2(sx, sy) * r * 0.72;
                    outlined_line(corner, corner - vec2(sx * arm, 0.0), thick, color, o);
                    outlined_line(corner, corner - vec2(0.0, sy * arm), thick, color, o);
                }
            }
        }

        if let Some(progress) = me.reload {
            let r = ui.px(26.0);
            let t = ui.px(2.5);
            draw_arc(c.x, c.y, 48, r, 0.0, t, 360.0, alpha(SHADOW, 0.6));
            draw_arc(c.x, c.y, 48, r, -90.0, t, 360.0 * progress.clamp(0.0, 1.0), alpha(ACCENT, 0.9));
        }
    }

    fn draw_marker(&self, ui: &Ui, c: Vec2) {
        let m = &self.marker;
        if m.visible() {
            let t = m.age / m.life();
            let a = 1.0 - t * t;
            // Pops out, then settles: reads as an impact, not a blink.
            let pop = 1.0 + 0.35 * (1.0 - (m.age / 0.08).min(1.0));
            let w = m.weight();
            let (color, gap, len, thick) = if m.kill {
                (DANGER, 7.0, 13.0, 3.0)
            } else if m.headshot {
                (DANGER, 7.0, 11.0, 2.2)
            } else {
                (INK, 6.0, 7.0, 1.8)
            };
            let gap = ui.px(gap) * pop;
            let len = ui.px(len + (w - 1.0) * 2.0) * pop;
            let thick = ui.px(thick * w).max(1.5);
            let color = alpha(color, a);
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)] {
                let d = vec2(sx, sy).normalize();
                outlined_line(c + d * gap, c + d * (gap + len), thick, color, 1.0);
            }
            if m.headshot || m.kill {
                // The distinct headshot shape: a ring closing around the X.
                let r = gap + len + ui.px(4.0) * (1.0 + t);
                draw_circle_lines(c.x, c.y, r, ui.px(1.5), alpha(color, a * 0.8));
            }
        }

        if let Some(frag) = &self.frag {
            let a = fade(frag.age, super::FRAG_LIFE, 0.08, 0.4);
            let y = c.y + ui.px(64.0) - ui.px(6.0) * (1.0 - (frag.age / 0.15).min(1.0));
            let size = Size::Body;
            let label = "FRAGGED ";
            let lw = self.fonts.measure(ui, label, Size::Small, Face::Hud);
            let nw = self.fonts.measure(ui, &frag.victim, size, Face::Ui);
            let head = if frag.headshot { ui.px(22.0) } else { 0.0 };
            let x = c.x - (lw + nw + head) * 0.5;
            self.fonts.text(ui, label, x, y, Size::Small, Face::Hud, alpha(DANGER, a));
            self.fonts.text(ui, &frag.victim, x + lw, y, size, Face::Ui, alpha(INK, a));
            if frag.headshot {
                icon_headshot(x + lw + nw + ui.px(12.0), y - ui.cap(size) * 0.5, ui.px(14.0), alpha(DANGER, a));
            }
        }
    }

    fn draw_numbers(&self, ui: &Ui, c: Vec2) {
        for (n, age) in self.numbers.log.iter() {
            let t = age / NUMBER_LIFE;
            let a = fade(age, NUMBER_LIFE, 0.0, 0.3);
            let rise = ui.px(34.0) * (1.0 - (1.0 - t) * (1.0 - t));
            let x = c.x + ui.px(26.0) + n.drift * ui.px(14.0);
            let y = c.y - ui.px(14.0) - rise;
            let (color, size) = if n.headshot { (DANGER, Size::Title) } else { (INK, Size::Body) };
            let text = n.amount.to_string();
            self.fonts.text(ui, &text, x, y, size, Face::Hud, alpha(color, a));
        }
    }

    fn draw_arrows(&self, ui: &Ui, state: &ClientState, c: Vec2) {
        let me = vec2(state.me.x, state.me.y);
        let radius = ui.px(104.0);
        for (arrow, age) in self.arrows.iter() {
            let rel = damage_angle(me, state.me.yaw, arrow.from);
            let a = fade(age, ARROW_LIFE, 0.05, 0.6);
            let heavy = (arrow.damage as f32 / 40.0).clamp(0.0, 1.0);
            let span = 34.0 + heavy * 16.0;
            let thick = ui.px(5.0 + heavy * 4.0);
            // draw_arc measures from +x, clockwise on screen; our 0 is "up".
            let screen = (rel - FRAC_PI_2).to_degrees();
            draw_arc(c.x, c.y, 40, radius, screen - span * 0.5, thick, span, alpha(DANGER, a * 0.85));
            let dir = screen_dir(rel);
            let side = vec2(-dir.y, dir.x);
            let base = c + dir * (radius + thick + ui.px(2.0));
            let tip = base + dir * ui.px(11.0);
            let w = ui.px(8.0);
            draw_triangle(tip, base + side * w, base - side * w, alpha(DANGER, a));
        }
    }

    fn draw_prompts(&self, ui: &Ui, state: &ClientState, c: Vec2) {
        let mut y = c.y + ui.px(92.0);
        if state.me.protected {
            let pulse = (state.time * 4.0).sin() * 0.25 + 0.75;
            let label = "SPAWN PROTECTION";
            let w = self.fonts.measure(ui, label, Size::Tiny, Face::Hud);
            let icon = ui.px(12.0);
            let x = c.x - (w + icon + ui.px(6.0)) * 0.5;
            icon_shield(x + icon * 0.5, y - ui.cap(Size::Tiny) * 0.5, icon, alpha(ACCENT, pulse));
            self.fonts.text(ui, label, x + icon + ui.px(6.0), y, Size::Tiny, Face::Hud, alpha(ACCENT, pulse));
            y += ui.px(20.0);
        }
        let Some(snap) = &state.my_snap else { return };
        if snap.weapon != state.me.weapon || state.me.reload.is_some() {
            return;
        }
        let spec = snap.weapon.spec();
        if snap.mag == 0 {
            let blink = ((state.time * 3.0).fract() < 0.6) as i32 as f32;
            let (label, color) = if snap.reserve == 0 && !spec.infinite_reserve {
                ("NO AMMO", DANGER)
            } else {
                ("RELOAD  [R]", WARN)
            };
            let a = 0.35 + 0.65 * blink.max(self.dry_flash);
            self.fonts.text_at(ui, label, c.x, y, Size::Small, Face::Hud, alpha(color, a), Align::Center);
        }
    }
}
