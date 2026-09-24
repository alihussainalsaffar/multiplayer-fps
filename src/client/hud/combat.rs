//! The crosshair area: reticle, hit and frag confirms, damage numbers,
//! damage direction arcs, and the screen-edge washes.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use macroquad::prelude::*;

use super::model::*;
use super::style::*;
use super::Hud;
use crate::client::settings::Settings;
use crate::client::state::ClientState;
use crate::game::Weapon;

/// Streaks in the sprint wash.
const SPEED_LINES: usize = 36;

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
        self.draw_speed_with(ui, state);
    }

    /// Just the sprint and slide wash, for a caller that draws no other HUD
    /// (the render preview).
    pub fn draw_speed(&self, state: &ClientState) {
        self.draw_speed_with(&Ui::now(), state);
    }

    /// Moving fast: the edges of the view darken a touch and faint streaks
    /// race out past them, stronger as a slide kicks off.
    fn draw_speed_with(&self, ui: &Ui, state: &ClientState) {
        let me = &state.me;
        if !me.alive {
            return;
        }
        let (sprint, slide) = crate::client::render::viewmodel::gait_blends(me);
        // Sights up, the eye is on the target, not the rush.
        let s = sprint.max(slide * (0.6 + 0.4 * me.slide)) * (1.0 - me.aim.clamp(0.0, 1.0));
        if s <= 0.01 {
            return;
        }
        draw_vignette(&self.vignette, ui, Color::new(0.0, 0.0, 0.0, 0.28 * s));
        let reach = (ui.sw * ui.sw + ui.sh * ui.sh).sqrt() * 0.5;
        let thick = ui.px(1.5).max(1.0);
        for i in 0..SPEED_LINES {
            // A fixed scatter of angles, each streak on its own clock.
            let seed = (i as f32 * 12.9898).sin() * 43_758.547;
            let jitter = seed - seed.floor();
            let angle = (i as f32 + jitter * 0.8) / SPEED_LINES as f32 * TAU;
            let k = (state.time * (1.3 + jitter) + jitter * 7.0).fract();
            let dir = vec2(angle.cos(), angle.sin());
            let inner = reach * (0.55 + 0.35 * k);
            let outer = inner + reach * (0.08 + 0.1 * jitter);
            let a = 0.16 * s * (k * PI).sin();
            let (p, q) = (vec2(ui.cx, ui.cy) + dir * inner, vec2(ui.cx, ui.cy) + dir * outer);
            draw_line(p.x, p.y, q.x, q.y, thick, Color::new(1.0, 1.0, 1.0, a));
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
        // A sprint carries the gun low and cannot fire: the crosshair
        // all but goes with it.
        let (sprint, _) = crate::client::render::viewmodel::gait_blends(me);
        let shown = crosshair_alpha(weapon.spec().scoped, me.aim) * (1.0 - 0.85 * sprint);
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

    /// Share of spawn protection left, 1 down to 0, while it lasts: timed
    /// from when it was first seen on (the server ends it early if we
    /// fire, and the flag says so).
    fn protection_left(&self, state: &ClientState) -> Option<f32> {
        if !state.me.protected {
            self.protected_since.set(None);
            return None;
        }
        let since = match self.protected_since.get() {
            // A clock that went backwards is a fresh HUD clock: start over.
            Some(start) if start <= state.time => start,
            _ => {
                self.protected_since.set(Some(state.time));
                state.time
            }
        };
        let total = crate::game::SPAWN_PROTECTION.max(0.1);
        Some((1.0 - (state.time - since) / total).clamp(0.0, 1.0))
    }

    /// Spawn protection under the crosshair: a shield in a ring that drains
    /// as it runs out, and what it is. Returns the bottom edge.
    fn draw_protection(&self, ui: &Ui, state: &ClientState, x: f32, top: f32, left: f32) -> f32 {
        let r = ui.px(20.0);
        let c = vec2(x, top + r);
        // Faster and brighter as it runs out.
        let rate = 4.0 + 6.0 * (1.0 - left);
        let pulse = (state.time * rate).sin() * 0.5 + 0.5;
        draw_circle(c.x, c.y, r + ui.px(3.0), alpha(PANEL, 0.75));
        let thick = ui.px(3.0);
        draw_arc(c.x, c.y, 48, r, 0.0, thick, 360.0, alpha(ACCENT, 0.18));
        // draw_arc measures from +x, clockwise on screen: start at the top
        // and keep what is left, so it drains the way a clock runs.
        let span = 360.0 * left;
        draw_arc(c.x, c.y, 48, r, -90.0 + (360.0 - span), thick, span, alpha(ACCENT, 0.95));
        icon_shield(c.x, c.y, ui.px(19.0), alpha(ACCENT, 0.7 + 0.3 * pulse));
        let secs = left * crate::game::SPAWN_PROTECTION;
        let label = format!("PROTECTED  {secs:.1}");
        let base = c.y + r + ui.px(18.0);
        self.fonts.text_at(ui, &label, x, base, Size::Tiny, Face::Hud, alpha(ACCENT, 0.75 + 0.25 * pulse), Align::Center);
        base
    }

    fn draw_prompts(&self, ui: &Ui, state: &ClientState, c: Vec2) {
        let mut y = c.y + ui.px(92.0);
        if let Some(left) = self.protection_left(state) {
            y = self.draw_protection(ui, state, c.x, y, left) + ui.px(8.0);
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
