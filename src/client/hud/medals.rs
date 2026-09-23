//! Medal banners under the crosshair, and the emblems they (and the
//! end-of-match panel) are drawn with. Every emblem is procedural: a plate
//! whose shape and colour grow with the medal's rank, and a glyph for the
//! medal itself.

use std::f32::consts::{PI, TAU};

use macroquad::prelude::*;

use super::model::*;
use super::style::*;
use super::Hud;
use crate::client::stats::Medal;
use crate::game::Weapon;

const SILVER: Color = Color::new(0.80, 0.85, 0.92, 1.0);
const GOLD: Color = Color::new(1.0, 0.80, 0.28, 1.0);
const LEGEND: Color = Color::new(1.0, 0.44, 0.20, 1.0);

/// Bolder for grander medals: silver, cyan, gold, then a hot legendary orange.
pub fn medal_color(medal: Medal) -> Color {
    match medal_tier(medal) {
        0 => SILVER,
        1 => ACCENT,
        2 => GOLD,
        _ => LEGEND,
    }
}

/// A star with `points` points, filled.
fn star(c: Vec2, outer: f32, inner: f32, points: usize, spin: f32, color: Color) {
    let step = TAU / points as f32;
    for i in 0..points {
        let a = spin - PI * 0.5 + i as f32 * step;
        let tip = c + vec2(a.cos(), a.sin()) * outer;
        let l = c + vec2((a - step * 0.5).cos(), (a - step * 0.5).sin()) * inner;
        let r = c + vec2((a + step * 0.5).cos(), (a + step * 0.5).sin()) * inner;
        draw_triangle(c, l, tip, color);
        draw_triangle(c, tip, r, color);
    }
}

/// Upward chevrons, stacked: one per kill in the chain.
fn chevrons(c: Vec2, s: f32, n: usize, color: Color) {
    let t = s * 0.16;
    let w = s * 0.5;
    let h = s * 0.26;
    let gap = s * 0.26;
    let top = c.y - (n as f32 - 1.0) * gap * 0.5 - h * 0.5;
    for i in 0..n {
        let y = top + i as f32 * gap;
        draw_line(c.x - w, y + h, c.x, y, t, color);
        draw_line(c.x, y, c.x + w, y + h, t, color);
        draw_circle(c.x, y, t * 0.5, color);
    }
}

fn skull(c: Vec2, s: f32, color: Color, hole: Color) {
    let r = s * 0.40;
    let top = c + vec2(0.0, -s * 0.08);
    draw_circle(top.x, top.y, r, color);
    draw_rectangle(c.x - r * 0.62, top.y + r * 0.4, r * 1.24, r * 0.72, color);
    let eye = r * 0.30;
    draw_circle(top.x - r * 0.40, top.y + r * 0.12, eye, hole);
    draw_circle(top.x + r * 0.40, top.y + r * 0.12, eye, hole);
    draw_triangle(
        vec2(top.x, top.y + r * 0.42),
        vec2(top.x - r * 0.12, top.y + r * 0.66),
        vec2(top.x + r * 0.12, top.y + r * 0.66),
        hole,
    );
    let teeth = top.y + r * 1.12;
    for i in -1..=1 {
        let tx = c.x + i as f32 * r * 0.28;
        draw_line(tx, teeth - r * 0.14, tx, teeth, (r * 0.08).max(1.0), hole);
    }
}

fn bolt(c: Vec2, s: f32, color: Color) {
    let p = |x: f32, y: f32| c + vec2(x, y) * s;
    draw_triangle(p(0.10, -0.50), p(-0.26, 0.06), p(0.02, 0.06), color);
    draw_triangle(p(0.10, -0.50), p(0.02, 0.06), p(0.14, -0.06), color);
    draw_triangle(p(-0.10, 0.50), p(0.26, -0.06), p(-0.02, -0.06), color);
    draw_triangle(p(-0.10, 0.50), p(-0.02, -0.06), p(-0.14, 0.06), color);
}

fn crown(c: Vec2, s: f32, color: Color) {
    let p = |x: f32, y: f32| c + vec2(x, y) * s;
    let base_top = c.y + s * 0.10;
    draw_rectangle(c.x - s * 0.42, base_top, s * 0.84, s * 0.22, color);
    for (x, h) in [(-0.42, 0.40), (0.0, 0.52), (0.42, 0.40)] {
        let tip = p(x * 0.86, -h + 0.06);
        draw_triangle(vec2(c.x + (x - 0.22) * s, base_top + 1.0), vec2(c.x + (x + 0.22) * s, base_top + 1.0), tip, color);
        draw_circle(tip.x, tip.y, s * 0.07, color);
    }
}

fn droplet(c: Vec2, s: f32, color: Color) {
    let r = s * 0.30;
    let body = c + vec2(0.0, s * 0.14);
    draw_circle(body.x, body.y, r, color);
    draw_triangle(
        vec2(body.x - r * 0.92, body.y - r * 0.38),
        vec2(body.x + r * 0.92, body.y - r * 0.38),
        vec2(body.x, c.y - s * 0.46),
        color,
    );
    // A highlight so it reads as liquid, not a pin.
    draw_circle(body.x - r * 0.38, body.y - r * 0.1, r * 0.2, Color::new(1.0, 1.0, 1.0, 0.45 * color.a));
}

/// The medal's own mark inside the plate, `s` across.
fn glyph(medal: Medal, c: Vec2, s: f32, color: Color, a: f32) {
    let hole = Color::new(0.05, 0.06, 0.09, a);
    match medal {
        Medal::Headshot => icon_headshot(c.x, c.y, s * 0.95, color),
        Medal::Humiliation => icon_weapon(Weapon::Pistol, c.x + s * 0.06, c.y + s * 0.03, s * 0.46, color),
        Medal::FirstBlood => droplet(c, s, alpha(DANGER, a)),
        Medal::Shutdown => {
            let r = s * 0.36;
            let t = (s * 0.12).max(1.5);
            draw_circle_lines(c.x, c.y, r, t, color);
            let d = r * 0.70;
            draw_line(c.x - d, c.y + d, c.x + d, c.y - d, t, color);
        }
        Medal::DoubleKill => chevrons(c, s, 2, color),
        Medal::TripleKill => chevrons(c, s, 3, color),
        Medal::MultiKill => chevrons(c, s * 0.86, 4, color),
        Medal::KillingSpree => star(c, s * 0.46, s * 0.19, 5, 0.0, color),
        Medal::Rampage => skull(c, s, color, hole),
        Medal::Unstoppable => bolt(c, s * 0.96, color),
        Medal::Godlike => crown(c, s * 0.95, color),
    }
}

/// A medal's emblem centred on `c`, `r` its plate radius. `time` spins the
/// rays of the grandest ones; `a` is overall opacity.
pub fn draw_emblem(medal: Medal, c: Vec2, r: f32, time: f32, a: f32) {
    let tier = medal_tier(medal);
    let color = medal_color(medal);
    let dark = Color::new(0.04, 0.05, 0.08, 0.88 * a);
    let edge = (r * 0.09).max(1.5);

    // Behind the plate: a soft glow for gold and up, rays for legendary.
    if tier >= 2 {
        let pulse = if tier == 3 { (time * 5.0).sin() * 0.5 + 0.5 } else { 0.5 };
        for (k, grow) in [1.55f32, 1.35, 1.18].iter().enumerate() {
            let ga = (0.06 + 0.04 * k as f32) * (0.7 + 0.6 * pulse);
            draw_circle(c.x, c.y, r * grow, alpha(color, a * ga));
        }
    }
    if tier == 3 {
        star(c, r * 1.62, r * 0.9, 12, time * 0.6, alpha(color, a * 0.30));
    }

    // Laurels from cyan up: leaves climbing both sides from the bottom,
    // more of them the grander the medal.
    if tier >= 1 {
        let leaves = 2 + tier as usize;
        let leaf = alpha(mix(color, WHITE, 0.1), a * 0.9);
        for side in [-1.0f32, 1.0] {
            for i in 0..leaves {
                // Screen angles: PI/2 is straight down; step up the side.
                let ang = PI * 0.5 + side * (0.62 + i as f32 * 0.40);
                let at = c + vec2(ang.cos(), ang.sin()) * r * 1.24;
                // Along the rim, pointing up the wreath.
                let rot = (ang + side * PI * 0.5).to_degrees() + side * 24.0;
                draw_ellipse(at.x, at.y, r * 0.24, r * 0.10, rot, leaf);
            }
        }
    }

    // The plate: rounder for plain medals, more faceted the grander they are.
    let sides: u8 = match tier {
        0 => 24,
        1 => 6,
        2 => 8,
        _ => 10,
    };
    let rot = if sides == 6 { 30.0 } else { 90.0 / sides as f32 };
    draw_poly(c.x, c.y, sides, r + edge, rot, alpha(SHADOW, a * 0.7));
    draw_poly(c.x, c.y, sides, r, rot, dark);
    draw_poly(c.x, c.y, sides, r, rot, alpha(color, a * 0.16));
    draw_poly_lines(c.x, c.y, sides, r, rot, edge, alpha(color, a));
    if tier >= 1 {
        draw_poly_lines(c.x, c.y, sides, r * 0.80, rot, (edge * 0.45).max(1.0), alpha(color, a * 0.45));
    }

    let ink = match tier {
        0 => INK,
        1 => mix(INK, color, 0.55),
        _ => mix(INK, color, 0.35),
    };
    glyph(medal, c, r * 1.05, alpha(ink, a), a);
}

impl Hud {
    /// The current medal banner, centred below the crosshair's text lines.
    pub(super) fn draw_medal(&self, ui: &Ui, time: f32) {
        let Some((medal, age)) = self.medals.current() else { return };
        let (scale, a) = medal_pop(age);
        if a <= 0.003 {
            return;
        }
        let color = medal_color(medal);
        let tier = medal_tier(medal);
        let c = vec2(ui.cx, ui.cy + ui.px(150.0));
        let r = ui.px(25.0 + 2.0 * tier as f32) * scale;

        // A shockwave ring as it lands.
        let ring_t = (age / 0.45).clamp(0.0, 1.0);
        if ring_t < 1.0 {
            let rr = r * (1.0 + ring_t * 1.4);
            draw_circle_lines(c.x, c.y, rr, ui.px(3.0) * (1.0 - ring_t), alpha(color, a * (1.0 - ring_t) * 0.8));
        }
        draw_emblem(medal, c, r, time, a);

        // Title under the plate, flashing white as it lands, with rules
        // either side that draw outwards.
        let base = c.y + ui.px(56.0) + ui.px(2.0) * tier as f32;
        let flash = 1.0 - (age / 0.35).clamp(0.0, 1.0);
        let title_color = alpha(mix(if tier == 0 { INK } else { color }, WHITE, flash * 0.8), a);
        let title = medal.title();
        let tw = self.fonts.measure(ui, title, Size::Title, Face::Hud);
        self.fonts.text(ui, title, c.x - tw * 0.5, base, Size::Title, Face::Hud, title_color);
        let grow = ((age - 0.08) / 0.3).clamp(0.0, 1.0);
        let rule_y = base - ui.cap(Size::Title) * 0.5;
        let rule = ui.px(46.0) * (1.0 - (1.0 - grow).powi(3));
        let gap = tw * 0.5 + ui.px(12.0);
        let th = ui.px(2.0).max(1.0);
        for side in [-1.0f32, 1.0] {
            let x0 = c.x + side * gap;
            let x1 = x0 + side * rule;
            draw_line(x0, rule_y, x1, rule_y, th, alpha(color, a * 0.85));
            draw_circle(x1, rule_y, th * 1.3, alpha(color, a));
        }

        // How many more are lined up.
        let waiting = self.medals.waiting();
        if waiting > 0 {
            let label = format!("+{waiting}");
            let lx = c.x + r + ui.px(16.0);
            self.fonts.text(ui, &label, lx, c.y + ui.cap(Size::Small) * 0.5, Size::Small, Face::Hud, alpha(DIM, a));
        }
    }
}
