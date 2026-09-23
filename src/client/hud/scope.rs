//! The scope overlay: what a scoped gun shows once it is up to the eye.
//!
//! Black outside a large round lens with a soft edge and a faint rim, a
//! gentle darkening toward the rim inside, and a fine duplex reticle: thick
//! posts at the edge, a thin cross with a gap in the middle, mil-dots along
//! it and a lit centre dot. The lens is one texture made at load time, so a
//! frame draws a handful of quads and lines.
//!
//! Polish on top: the lens drifts a little against the reticle as the view
//! turns (parallax; the reticle stays on the aim point), a few dark rings
//! inside the edge stand in for depth of field, a faint red and blue fringe
//! splits the rim, and the edges close in from wider as the scope comes up.
//! Beside the reticle a small arc shows the rail gun charging for its next
//! shot, and under it a breath bar while breath is held or coming back.

use macroquad::prelude::*;

use super::style::*;

/// Radius of the lens, as a share of the screen height.
pub const LENS: f32 = 0.45;
/// The lens edge sits this far out from the centre of its texture (as a
/// share of the half size); the rest of the texture is the soft edge fading
/// to black.
const EDGE: f32 = 0.9;
/// Texels across the lens texture: enough that the soft edge stays smooth
/// on a 4K screen.
const TEXELS: u16 = 512;
/// Mil-dots along each arm of the thin cross, spaced this share of the
/// lens radius apart.
const MIL_DOTS: usize = 4;
const MIL: f32 = 0.1;
/// Where the thin cross gives way to the thick posts, as a share of the radius.
const POSTS_FROM: f32 = 0.5;
/// As the scope comes up its edges close in from this many radii.
const CLOSE_FROM: f32 = 1.3;
/// The furthest the lens drifts off the reticle, design pixels.
pub const DRIFT_LIMIT: f32 = 22.0;

pub struct Scope {
    lens: Texture2D,
}

impl Scope {
    pub fn new() -> Scope {
        Scope {
            lens: lens_texture(),
        }
    }

    /// Draw the overlay faded in by `strength` (0..1), the lens `drift`
    /// screen pixels off the reticle (which stays dead centre, on the aim
    /// point). As it comes in the lens also closes down from wider, which
    /// reads as the eye settling in behind the scope.
    pub fn draw(&self, ui: &Ui, strength: f32, drift: Vec2) {
        let s = strength.clamp(0.0, 1.0);
        if s <= 0.003 {
            return;
        }
        let c = vec2(ui.cx, ui.cy);
        let r = radius(ui, s);
        let lens = c + drift;
        self.draw_lens(ui, lens, r, s);
        draw_depth(ui, lens, r, s);
        draw_reticle(ui, c, r, s);
    }

    fn draw_lens(&self, ui: &Ui, c: Vec2, r: f32, s: f32) {
        // The texture's lens edge is at EDGE of its half size.
        let half = r / EDGE;
        let (x0, y0, x1, y1) = (c.x - half, c.y - half, c.x + half, c.y + half);
        draw_texture_ex(
            &self.lens,
            x0,
            y0,
            Color::new(1.0, 1.0, 1.0, s),
            DrawTextureParams {
                dest_size: Some(vec2(half * 2.0, half * 2.0)),
                ..Default::default()
            },
        );
        // Black out whatever the square leaves: the sides on a wide screen,
        // and all round while the lens is still closing in.
        let black = Color::new(0.0, 0.0, 0.0, s);
        if x0 > 0.0 {
            draw_rectangle(0.0, 0.0, x0, ui.sh, black);
        }
        if x1 < ui.sw {
            draw_rectangle(x1, 0.0, ui.sw - x1, ui.sh, black);
        }
        let (left, width) = (x0.max(0.0), x1.min(ui.sw) - x0.max(0.0));
        if y0 > 0.0 {
            draw_rectangle(left, 0.0, width, y0, black);
        }
        if y1 < ui.sh {
            draw_rectangle(left, y1, width, ui.sh - y1, black);
        }
    }
}

impl Default for Scope {
    fn default() -> Scope {
        Scope::new()
    }
}

/// The lens radius on screen at strength `s`: closing in from
/// [`CLOSE_FROM`] radii to its own.
pub fn radius(ui: &Ui, s: f32) -> f32 {
    let open = 1.0 - s.clamp(0.0, 1.0);
    ui.sh * LENS * (1.0 + (CLOSE_FROM - 1.0) * open * open * (3.0 - 2.0 * open))
}

/// The edge of the lens: a few dark rings stacked inside it (a cheap depth
/// of field: the rim goes soft and dim before the black), then a faint red
/// and blue fringe either side of it, as a real lens splits colour there.
fn draw_depth(ui: &Ui, c: Vec2, r: f32, s: f32) {
    for k in 0..5 {
        let at = r * (0.985 - k as f32 * 0.022);
        draw_circle_lines(c.x, c.y, at, r * 0.024, Color::new(0.0, 0.0, 0.0, 0.07 * s));
    }
    let split = ui.px(1.5);
    let w = ui.px(2.0).max(1.5);
    draw_circle_lines(
        c.x - split,
        c.y - split * 0.5,
        r * 0.975,
        w,
        Color::new(1.0, 0.25, 0.2, 0.10 * s),
    );
    draw_circle_lines(
        c.x + split,
        c.y + split * 0.5,
        r * 0.975,
        w,
        Color::new(0.25, 0.5, 1.0, 0.10 * s),
    );
}

/// The rail gun readying its next shot: a short arc to the lower right of
/// the reticle, filling as `ready` goes 0..1, a brighter flash the moment it
/// is full (`since_ready` seconds ago).
pub fn draw_readiness(ui: &Ui, r: f32, ready: f32, since_ready: f32, s: f32) {
    let c = vec2(ui.cx, ui.cy);
    let ready = ready.clamp(0.0, 1.0);
    let radius = r * 0.2;
    let thick = ui.px(3.0).max(2.0);
    // draw_arc measures degrees clockwise on screen from +x: this sits in
    // the quarter between the right and lower arms of the cross.
    let (from, span) = (18.0, 54.0);
    draw_arc(
        c.x,
        c.y,
        24,
        radius,
        from,
        thick,
        span,
        Color::new(0.0, 0.0, 0.0, 0.35 * s),
    );
    let (color, a) = if ready >= 1.0 {
        let flash = (1.0 - since_ready / 0.3).clamp(0.0, 1.0);
        (ACCENT, 0.7 + 0.3 * flash)
    } else {
        (WARN, 0.75)
    };
    if ready > 0.0 {
        draw_arc(
            c.x,
            c.y,
            24,
            radius,
            from,
            thick,
            span * ready,
            alpha(color, a * s),
        );
    }
}

/// How a breath bar looks: how full, and in what colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Breath {
    pub left: f32,
    pub holding: bool,
    pub winded: bool,
}

impl Breath {
    /// The bar's colour: calm while held, plain while it comes back, red
    /// once it has run out.
    pub fn color(self) -> Color {
        if self.winded || self.left <= 0.02 {
            DANGER
        } else if self.holding {
            ACCENT
        } else {
            INK
        }
    }
}

/// A small breath bar under the reticle, faded by `a`.
pub fn draw_breath(ui: &Ui, r: f32, breath: Breath, a: f32) {
    if a <= 0.003 {
        return;
    }
    let (w, h) = (r * 0.34, ui.px(4.0).max(3.0));
    let x = ui.cx - w * 0.5;
    let y = ui.cy + r * 0.64;
    let color = breath.color();
    draw_rectangle(
        x - 1.0,
        y - 1.0,
        w + 2.0,
        h + 2.0,
        Color::new(0.0, 0.0, 0.0, 0.55 * a),
    );
    draw_rectangle(x, y, w, h, alpha(color, 0.18 * a));
    draw_rectangle(
        x,
        y,
        w * breath.left.clamp(0.0, 1.0),
        h,
        alpha(color, 0.9 * a),
    );
}

/// The duplex reticle, faded by `s`.
fn draw_reticle(ui: &Ui, c: Vec2, r: f32, s: f32) {
    let ink = Color::new(0.02, 0.02, 0.03, 0.92 * s);
    // A faint light edge under the dark lines, so they still read against
    // the dark walls of a maze.
    let halo = Color::new(0.85, 0.9, 0.95, 0.16 * s);
    let thin = ui.px(1.1).max(1.0);
    let thick = ui.px(4.0).max(3.0);
    let gap = ui.px(9.0);
    let posts = r * POSTS_FROM;
    for d in [
        vec2(1.0, 0.0),
        vec2(-1.0, 0.0),
        vec2(0.0, 1.0),
        vec2(0.0, -1.0),
    ] {
        let line = |from: f32, to: f32, width: f32| {
            let (a, b) = (c + d * from, c + d * to);
            draw_line(a.x, a.y, b.x, b.y, width + 2.0, halo);
            draw_line(a.x, a.y, b.x, b.y, width, ink);
        };
        line(gap, posts, thin);
        // The posts run on under the black edge, so they have no end cap.
        line(posts, r * 1.05, thick);
        // Mil-dots along the thin arm, for holding over at range.
        for k in 1..=MIL_DOTS {
            let at = c + d * r * MIL * k as f32;
            if (at - c).length() > gap + ui.px(3.0) {
                draw_circle(at.x, at.y, ui.px(2.2), halo);
                draw_circle(at.x, at.y, ui.px(1.6), ink);
            }
        }
    }
    // The lit centre dot, where the rail lands.
    draw_circle(c.x, c.y, ui.px(2.4), Color::new(0.0, 0.0, 0.0, 0.7 * s));
    draw_circle(c.x, c.y, ui.px(1.5), alpha(DANGER, s));
}

/// Straight-alpha "over": `top` laid over `bottom`, each (rgb, a).
fn over(top: ([f32; 3], f32), bottom: ([f32; 3], f32)) -> ([f32; 3], f32) {
    let a = top.1 + bottom.1 * (1.0 - top.1);
    if a <= 0.0 {
        return ([0.0; 3], 0.0);
    }
    let rgb =
        std::array::from_fn(|i| (top.0[i] * top.1 + bottom.0[i] * bottom.1 * (1.0 - top.1)) / a);
    (rgb, a)
}

fn smoothstep(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The lens at a distance `d` from the centre, 1 at its edge: a faint cool
/// tint darkening toward the rim, a thin glint of rim light, then a soft
/// fall to black.
pub fn lens_texel(d: f32) -> ([f32; 3], f32) {
    let tint = (
        [0.03, 0.07, 0.08],
        0.05 + 0.3 * smoothstep((d - 0.45) / 0.55).powf(1.6),
    );
    let rim = (-((d - 0.975) / 0.012).powi(2)).exp() * 0.12;
    let glint = ([0.55, 0.65, 0.7], rim);
    let edge = ([0.0; 3], smoothstep((d - 0.965) / 0.035));
    over(edge, over(glint, tint))
}

fn lens_texture() -> Texture2D {
    let n = TEXELS as usize;
    let mut bytes = Vec::with_capacity(n * n * 4);
    for y in 0..n {
        for x in 0..n {
            let u = (x as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let v = (y as f32 + 0.5) / n as f32 * 2.0 - 1.0;
            let (rgb, a) = lens_texel((u * u + v * v).sqrt() / EDGE);
            let byte = |c: f32| (c.clamp(0.0, 1.0) * 255.0).round() as u8;
            bytes.extend_from_slice(&[byte(rgb[0]), byte(rgb[1]), byte(rgb[2]), byte(a)]);
        }
    }
    let texture = Texture2D::from_rgba8(TEXELS, TEXELS, &bytes);
    texture.set_filter(FilterMode::Linear);
    texture
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_lens_is_clear_in_the_middle_and_black_past_its_edge() {
        let (_, centre) = lens_texel(0.0);
        assert!(centre < 0.1, "the middle is tinted {centre}");
        for d in [1.0, 1.05, 1.2, 1.5] {
            let (rgb, a) = lens_texel(d);
            assert!(
                a > 0.999 && rgb.iter().all(|&c| c < 0.01),
                "{d}: {rgb:?} {a}"
            );
        }
        // Darker all the way out: a vignette, then the soft edge.
        let mut last = 0.0;
        for step in 0..=100 {
            let (_, a) = lens_texel(step as f32 / 100.0);
            assert!(a >= last - 1e-4, "lighter at {step}");
            last = a;
        }
    }
    #[test]
    fn the_edges_close_in_from_wider_as_the_scope_comes_up() {
        let ui = Ui {
            sw: 1024.0,
            sh: 768.0,
            u: 1.0,
            cx: 512.0,
            cy: 384.0,
            margin: 18.0,
        };
        assert!((radius(&ui, 1.0) - 768.0 * LENS).abs() < 1e-3);
        assert!((radius(&ui, 0.0) - 768.0 * LENS * CLOSE_FROM).abs() < 1e-3);
        let mut last = f32::INFINITY;
        for step in 0..=20 {
            let r = radius(&ui, step as f32 / 20.0);
            assert!(r <= last);
            last = r;
        }
    }

    #[test]
    fn the_breath_bar_goes_red_when_breath_runs_out() {
        let calm = Breath {
            left: 0.6,
            holding: true,
            winded: false,
        };
        assert_eq!(calm.color(), ACCENT);
        assert_eq!(
            Breath {
                holding: false,
                ..calm
            }
            .color(),
            INK
        );
        assert_eq!(Breath { left: 0.0, ..calm }.color(), DANGER);
        assert_eq!(
            Breath {
                winded: true,
                ..calm
            }
            .color(),
            DANGER
        );
    }
}
