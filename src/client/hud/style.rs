//! One palette, one type scale, and the drawn icons every HUD element shares.
//!
//! Everything is sized in "design pixels" for a 1024x768 window and scaled by
//! `Ui::u`, so the HUD keeps its proportions at any resolution.

use macroquad::prelude::*;

use crate::game::{PickupKind, Team, Weapon};

// ---------------------------------------------------------------- palette

pub const INK: Color = Color::new(0.94, 0.96, 0.98, 1.0);
pub const DIM: Color = Color::new(0.60, 0.66, 0.73, 1.0);
pub const FAINT: Color = Color::new(0.38, 0.43, 0.50, 1.0);
pub const SHADOW: Color = Color::new(0.0, 0.0, 0.0, 0.6);
pub const PANEL: Color = Color::new(0.035, 0.05, 0.075, 0.62);
pub const PANEL_EDGE: Color = Color::new(1.0, 1.0, 1.0, 0.08);
pub const ACCENT: Color = Color::new(0.30, 0.86, 1.0, 1.0);
pub const GOOD: Color = Color::new(0.40, 0.95, 0.55, 1.0);
pub const WARN: Color = Color::new(1.0, 0.72, 0.22, 1.0);
pub const DANGER: Color = Color::new(1.0, 0.28, 0.26, 1.0);
pub const ARMOR: Color = Color::new(0.52, 0.66, 1.0, 1.0);
pub const OVERHEAL: Color = Color::new(0.80, 0.55, 1.0, 1.0);
pub const TEAM_RED: Color = Color::new(1.0, 0.36, 0.32, 1.0);
pub const TEAM_BLUE: Color = Color::new(0.34, 0.62, 1.0, 1.0);
pub const ROCKET_DOT: Color = Color::new(1.0, 0.6, 0.2, 1.0);

pub fn alpha(c: Color, a: f32) -> Color {
    Color::new(c.r, c.g, c.b, c.a * a.clamp(0.0, 1.0))
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    Color::new(
        a.r + (b.r - a.r) * t,
        a.g + (b.g - a.g) * t,
        a.b + (b.b - a.b) * t,
        a.a + (b.a - a.a) * t,
    )
}

pub fn team_color(team: Team) -> Color {
    match team {
        Team::Red => TEAM_RED,
        Team::Blue => TEAM_BLUE,
        Team::None => INK,
    }
}

pub fn hex_color(rgb: u32) -> Color {
    Color::new(
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
        1.0,
    )
}

/// Health colour: calm while healthy, amber when hurt, red when critical.
pub fn health_color(health: i32) -> Color {
    let h = health as f32;
    if health > 100 {
        OVERHEAL
    } else if h >= 60.0 {
        mix(WARN, GOOD, (h - 60.0) / 25.0)
    } else if h >= 25.0 {
        mix(DANGER, WARN, (h - 25.0) / 35.0)
    } else {
        DANGER
    }
}

pub fn pickup_color(kind: PickupKind) -> Color {
    match kind {
        PickupKind::Health => GOOD,
        PickupKind::MegaHealth => OVERHEAL,
        PickupKind::Armor => ARMOR,
        PickupKind::Ammo => WARN,
        PickupKind::Weapon(_) => INK,
    }
}

// ------------------------------------------------------------- type scale

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// Labels, stats, small caps.
    Tiny,
    /// Kill feed, chat, scoreboard rows.
    Small,
    Body,
    Title,
    /// Health and ammo numbers.
    Big,
    /// Banners and the countdown.
    Huge,
}

impl Size {
    fn design_px(self) -> f32 {
        match self {
            Size::Tiny => 12.0,
            Size::Small => 15.0,
            Size::Body => 18.0,
            Size::Title => 26.0,
            Size::Big => 42.0,
            Size::Huge => 72.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    /// Numbers and headings.
    Hud,
    /// Names and running text.
    Ui,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Screen metrics for one frame.
#[derive(Debug, Clone, Copy)]
pub struct Ui {
    pub sw: f32,
    pub sh: f32,
    /// Design pixel to screen pixel.
    pub u: f32,
    /// Screen centre.
    pub cx: f32,
    pub cy: f32,
    pub margin: f32,
}

impl Ui {
    pub fn now() -> Ui {
        let (sw, sh) = (screen_width(), screen_height());
        // The smaller axis decides, so a very wide window does not blow the
        // HUD up past its height, and 1024x768 is exactly 1.0.
        let u = (sh / 768.0).min(sw / 1024.0).clamp(0.7, 3.0);
        Ui {
            sw,
            sh,
            u,
            cx: (sw * 0.5).round(),
            cy: (sh * 0.5).round(),
            margin: (18.0 * u).round(),
        }
    }

    pub fn px(&self, v: f32) -> f32 {
        v * self.u
    }

    pub fn font_px(&self, size: Size) -> u16 {
        (size.design_px() * self.u).round().clamp(8.0, 400.0) as u16
    }

    /// Approximate cap height, for centring text vertically in a box.
    pub fn cap(&self, size: Size) -> f32 {
        self.font_px(size) as f32 * 0.70
    }
}

// ------------------------------------------------------------------ fonts

pub struct Fonts {
    hud: Option<Font>,
    ui: Option<Font>,
}

impl Fonts {
    pub async fn load() -> Fonts {
        let hud = load_font("assets/fonts/hud.ttf").await;
        let ui = load_font("assets/fonts/ui.ttf").await;
        Fonts {
            // Either file stands in for the other, so one font is enough for a
            // consistent HUD; neither means macroquad's built-in font.
            hud: hud.clone().or_else(|| ui.clone()),
            ui: ui.or(hud),
        }
    }

    pub fn face(&self, face: Face) -> Option<&Font> {
        match face {
            Face::Hud => self.hud.as_ref(),
            Face::Ui => self.ui.as_ref(),
        }
    }

    pub fn loaded(&self) -> (bool, bool) {
        (self.hud.is_some(), self.ui.is_some())
    }

    pub fn measure(&self, ui: &Ui, s: &str, size: Size, face: Face) -> f32 {
        measure_text(s, self.face(face), ui.font_px(size), 1.0).width
    }

    /// Draws with a drop shadow (readable over any part of the world) and
    /// returns the advance, so runs of text can be chained without measuring.
    #[allow(clippy::too_many_arguments)]
    pub fn text(&self, ui: &Ui, s: &str, x: f32, baseline: f32, size: Size, face: Face, color: Color) -> f32 {
        let font = self.face(face);
        let font_size = ui.font_px(size);
        let off = (ui.u * if font_size >= 30 { 2.0 } else { 1.0 }).max(1.0).round();
        let shadow = alpha(SHADOW, color.a);
        draw_text_ex(
            s,
            x.round() + off,
            baseline.round() + off,
            TextParams {
                font,
                font_size,
                color: shadow,
                ..Default::default()
            },
        );
        draw_text_ex(
            s,
            x.round(),
            baseline.round(),
            TextParams {
                font,
                font_size,
                color,
                ..Default::default()
            },
        )
        .width
    }

    /// Aligned text; measures only when it has to.
    #[allow(clippy::too_many_arguments)]
    pub fn text_at(
        &self,
        ui: &Ui,
        s: &str,
        x: f32,
        baseline: f32,
        size: Size,
        face: Face,
        color: Color,
        align: Align,
    ) -> f32 {
        let start = match align {
            Align::Left => x,
            Align::Center => x - self.measure(ui, s, size, face) * 0.5,
            Align::Right => x - self.measure(ui, s, size, face),
        };
        self.text(ui, s, start, baseline, size, face, color)
    }
}

async fn load_font(path: &str) -> Option<Font> {
    let bytes = load_file(path).await.ok()?;
    let mut font = load_ttf_font_from_bytes(&bytes).ok()?;
    font.set_filter(FilterMode::Linear);
    Some(font)
}

// ----------------------------------------------------------------- shapes

pub fn panel(x: f32, y: f32, w: f32, h: f32, a: f32) {
    draw_rectangle(x, y, w, h, alpha(PANEL, a));
    draw_rectangle_lines(x, y, w, h, 1.0, alpha(PANEL_EDGE, a));
}

/// A panel with a coloured strip down its left edge: the HUD's one accent
/// motif, used wherever a panel belongs to something (a team, the player).
pub fn tagged_panel(x: f32, y: f32, w: f32, h: f32, tag: Color, a: f32, ui: &Ui) {
    panel(x, y, w, h, a);
    draw_rectangle(x, y, ui.px(3.0).max(2.0), h, alpha(tag, a));
}

/// A bar with a dark track.
pub fn bar(x: f32, y: f32, w: f32, h: f32, fill: f32, color: Color, a: f32) {
    draw_rectangle(x, y, w, h, alpha(Color::new(0.0, 0.0, 0.0, 0.45), a));
    let f = fill.clamp(0.0, 1.0);
    if f > 0.0 {
        draw_rectangle(x, y, w * f, h, alpha(color, a));
    }
}

/// A line with a dark outline under it, so thin marks read on any backdrop.
pub fn outlined_line(a: Vec2, b: Vec2, thick: f32, color: Color, outline: f32) {
    let dir = (b - a).normalize_or_zero() * outline;
    draw_line(
        a.x - dir.x,
        a.y - dir.y,
        b.x + dir.x,
        b.y + dir.y,
        thick + outline * 2.0,
        alpha(SHADOW, color.a * 0.8),
    );
    draw_line(a.x, a.y, b.x, b.y, thick, color);
}

pub fn outlined_ring(c: Vec2, r: f32, thick: f32, color: Color, outline: f32) {
    draw_circle_lines(c.x, c.y, r, thick + outline * 2.0, alpha(SHADOW, color.a * 0.7));
    draw_circle_lines(c.x, c.y, r, thick, color);
}

pub fn outlined_dot(c: Vec2, r: f32, color: Color, outline: f32) {
    draw_circle(c.x, c.y, r + outline, alpha(SHADOW, color.a * 0.8));
    draw_circle(c.x, c.y, r, color);
}

// ------------------------------------------------------------------ icons

/// A medical cross filling a `s` x `s` box centred on (x, y).
pub fn icon_cross(x: f32, y: f32, s: f32, color: Color) {
    let t = s * 0.34;
    draw_rectangle(x - t * 0.5, y - s * 0.5, t, s, color);
    draw_rectangle(x - s * 0.5, y - t * 0.5, s, t, color);
}

/// A shield: square shoulders tapering to a point.
pub fn icon_shield(x: f32, y: f32, s: f32, color: Color) {
    let w = s * 0.86;
    let top = y - s * 0.5;
    let shoulder = y + s * 0.02;
    draw_rectangle(x - w * 0.5, top, w, shoulder - top, color);
    draw_triangle(
        vec2(x - w * 0.5, shoulder),
        vec2(x + w * 0.5, shoulder),
        vec2(x, y + s * 0.5),
        color,
    );
}

/// Head-with-reticle glyph for headshots.
pub fn icon_headshot(x: f32, y: f32, s: f32, color: Color) {
    let r = s * 0.36;
    let t = (s * 0.12).max(1.0);
    draw_circle_lines(x, y, r, t, color);
    draw_circle(x, y, t * 0.9, color);
    let arm = s * 0.5;
    draw_line(x - arm, y, x - r * 0.45, y, t, color);
    draw_line(x + r * 0.45, y, x + arm, y, t, color);
    draw_line(x, y - arm, x, y - r * 0.45, t, color);
    draw_line(x, y + r * 0.45, x, y + arm, t, color);
}

/// A skull-less "died" glyph: an X in a circle, used for world deaths.
pub fn icon_world(x: f32, y: f32, s: f32, color: Color) {
    let r = s * 0.42;
    let t = (s * 0.12).max(1.0);
    draw_circle_lines(x, y, r, t, color);
    let d = r * 0.5;
    draw_line(x - d, y - d, x + d, y + d, t, color);
    draw_line(x - d, y + d, x + d, y - d, t, color);
}

/// Weapon silhouettes as rectangles in a unit box (x, y, w, h), muzzle right.
fn weapon_parts(weapon: Weapon) -> &'static [[f32; 4]] {
    match weapon {
        Weapon::Pistol => &[
            [0.26, 0.16, 0.56, 0.28],
            [0.80, 0.20, 0.08, 0.12],
            [0.28, 0.44, 0.20, 0.52],
            [0.48, 0.44, 0.10, 0.18],
        ],
        Weapon::Smg => &[
            [0.00, 0.26, 0.14, 0.14],
            [0.12, 0.18, 0.56, 0.30],
            [0.68, 0.26, 0.26, 0.12],
            [0.20, 0.48, 0.12, 0.42],
            [0.42, 0.48, 0.12, 0.50],
            [0.30, 0.08, 0.14, 0.10],
        ],
        Weapon::Shotgun => &[
            [0.00, 0.28, 0.26, 0.30],
            [0.24, 0.20, 0.26, 0.32],
            [0.48, 0.20, 0.52, 0.13],
            [0.54, 0.36, 0.34, 0.14],
            [0.28, 0.52, 0.10, 0.34],
        ],
        Weapon::Railgun => &[
            [0.00, 0.30, 0.20, 0.30],
            [0.18, 0.18, 0.38, 0.40],
            [0.54, 0.33, 0.46, 0.12],
            [0.60, 0.20, 0.05, 0.38],
            [0.72, 0.20, 0.05, 0.38],
            [0.84, 0.20, 0.05, 0.38],
            [0.26, 0.58, 0.10, 0.34],
        ],
        Weapon::Rocket => &[
            [0.00, 0.22, 0.90, 0.34],
            [0.88, 0.14, 0.12, 0.50],
            [0.00, 0.16, 0.06, 0.46],
            [0.34, 0.56, 0.10, 0.36],
            [0.54, 0.56, 0.10, 0.24],
            [0.40, 0.04, 0.16, 0.18],
        ],
    }
}

/// Draws a weapon silhouette in a box whose width is 2.4x its height.
pub fn icon_weapon(weapon: Weapon, cx: f32, cy: f32, h: f32, color: Color) {
    let w = h * 2.4;
    let (x0, y0) = (cx - w * 0.5, cy - h * 0.5);
    for [x, y, pw, ph] in weapon_parts(weapon) {
        draw_rectangle(x0 + x * w, y0 + y * h, pw * w, ph * h, color);
    }
}

/// A combat knife filling an `s` x `s` box centred on (x, y), laid
/// diagonally, point up and to the right: the melee kill's icon.
pub fn icon_knife(x: f32, y: f32, s: f32, color: Color) {
    let p = |dx: f32, dy: f32| vec2(x + dx * s, y + dy * s);
    // Blade: a long wedge from the guard to the point.
    let (guard, tip, back) = (p(-0.10, 0.10), p(0.42, -0.36), p(-0.02, -0.02));
    draw_triangle(guard, tip, back, color);
    let edge = p(-0.16, 0.02);
    draw_triangle(guard, edge, tip, color);
    // Guard: a short bar across.
    let t = (s * 0.1).max(1.5);
    let (g0, g1) = (p(-0.22, 0.02), p(-0.02, 0.20));
    draw_line(g0.x, g0.y, g1.x, g1.y, t, color);
    // Handle, down and to the left.
    let (h0, h1) = (p(-0.13, 0.13), p(-0.36, 0.36));
    draw_line(h0.x, h0.y, h1.x, h1.y, t * 1.4, color);
    draw_circle(h1.x, h1.y, t * 0.75, color);
}

/// A frag grenade filling an `s` x `s` box centred on (x, y): an oval
/// pineapple body, the fuse on top, its lever standing off to the right and
/// the pin ring to the left.
pub fn icon_grenade(x: f32, y: f32, s: f32, color: Color) {
    let p = |dx: f32, dy: f32| vec2(x + dx * s, y + dy * s);
    let t = (s * 0.09).max(1.0);
    // Body.
    let body = p(-0.02, 0.13);
    draw_ellipse(body.x, body.y, s * 0.29, s * 0.35, 0.0, color);
    // Fuse: a neck and a wider cap.
    let neck = p(-0.10, -0.27);
    draw_rectangle(neck.x, neck.y, s * 0.16, s * 0.07, color);
    let cap = p(-0.14, -0.35);
    draw_rectangle(cap.x, cap.y, s * 0.24, s * 0.09, color);
    // Lever: off the cap, out and down, clear of the body so it reads.
    let l0 = p(0.10, -0.32);
    let l1 = p(0.27, -0.27);
    let l2 = p(0.37, -0.06);
    draw_line(l0.x, l0.y, l1.x, l1.y, t, color);
    draw_line(l1.x, l1.y, l2.x, l2.y, t, color);
    draw_circle(l1.x, l1.y, t * 0.5, color);
    // Pin ring.
    let ring = p(-0.27, -0.33);
    draw_circle_lines(ring.x, ring.y, s * 0.10, (t * 0.8).max(1.0), color);
    // Segment grooves, once the icon is big enough to hold them.
    if s >= 18.0 {
        let groove = Color::new(0.0, 0.0, 0.0, 0.40 * color.a);
        let gt = (s * 0.045).max(1.0);
        for dy in [0.02, 0.24] {
            let q = p(0.0, dy);
            let half = s * 0.27 * (1.0 - ((dy - 0.13) / 0.35).powi(2)).sqrt();
            draw_line(body.x - half, q.y, body.x + half, q.y, gt, groove);
        }
        draw_line(body.x, body.y - s * 0.33, body.x, body.y + s * 0.33, gt, groove);
    }
}

/// A figure standing, crouching or prone, `s` tall, standing on the floor
/// at `floor`, centred on `x`.
pub fn icon_stance(stance: crate::game::Stance, x: f32, floor: f32, s: f32, color: Color) {
    use crate::game::Stance;
    let t = (s * 0.10).max(1.5);
    let head = s * 0.095;
    let p = |dx: f32, dy: f32| vec2(x + dx * s, floor - dy * s);
    let limb = |a: Vec2, b: Vec2| {
        draw_line(a.x, a.y, b.x, b.y, t, color);
        draw_circle(b.x, b.y, t * 0.5, color);
    };
    match stance {
        Stance::Stand => {
            let (shoulder, hip) = (p(0.0, 0.76), p(0.0, 0.46));
            draw_circle(x, floor - 0.90 * s, head, color);
            limb(shoulder, hip);
            limb(hip, p(-0.10, 0.02));
            limb(hip, p(0.10, 0.02));
            limb(shoulder, p(-0.17, 0.47));
            limb(shoulder, p(0.17, 0.47));
            draw_circle(shoulder.x, shoulder.y, t * 0.55, color);
        }
        Stance::Crouch => {
            // Knees bent, leaning into a forward-held weapon.
            let (shoulder, hip, knee) = (p(0.07, 0.56), p(-0.08, 0.30), p(0.12, 0.26));
            draw_circle(x + 0.13 * s, floor - 0.68 * s, head, color);
            limb(shoulder, hip);
            limb(hip, knee);
            limb(knee, p(0.08, 0.02));
            limb(hip, p(-0.16, 0.02));
            limb(shoulder, p(0.24, 0.44));
            draw_circle(shoulder.x, shoulder.y, t * 0.55, color);
        }
        Stance::Prone => {
            // Flat, head up, arms out front; kept inside the same width.
            let k = 0.78;
            let q = |dx: f32, dy: f32| p(dx * k, dy);
            let (shoulder, hip) = (q(0.16, 0.08), q(-0.14, 0.06));
            draw_circle(x + 0.30 * k * s, floor - 0.15 * s, head, color);
            limb(shoulder, hip);
            limb(hip, q(-0.44, 0.03));
            limb(shoulder, q(0.44, 0.04));
            draw_circle(shoulder.x, shoulder.y, t * 0.55, color);
        }
    }
}

/// The stance figure for how this player is moving: a sprinter leaning
/// into a stride with the gun carried low, a slider sat back on one hip
/// with a leg out in front and a hand trailing, or else the stance itself
/// (a walk is the stance too, plus [`icon_quiet`] beside it). Same box and
/// floor as [`icon_stance`], facing right.
pub fn icon_gait(gait: crate::game::Gait, stance: crate::game::Stance, x: f32, floor: f32, s: f32, color: Color) {
    use crate::game::Gait;
    let t = (s * 0.10).max(1.5);
    let head = s * 0.095;
    let p = |dx: f32, dy: f32| vec2(x + dx * s, floor - dy * s);
    let limb = |a: Vec2, b: Vec2| {
        draw_line(a.x, a.y, b.x, b.y, t, color);
        draw_circle(b.x, b.y, t * 0.5, color);
    };
    match gait {
        Gait::Sprint => {
            // Leaning in, the front foot planted, the back heel kicked up,
            // the gun low across the body.
            let (shoulder, hip) = (p(0.07, 0.72), p(-0.05, 0.44));
            draw_circle(x + 0.13 * s, floor - 0.86 * s, head, color);
            limb(shoulder, hip);
            let knee = p(0.12, 0.26);
            limb(hip, knee);
            limb(knee, p(0.10, 0.02));
            let back = p(-0.14, 0.24);
            limb(hip, back);
            limb(back, p(-0.32, 0.30));
            let hand = p(0.19, 0.50);
            limb(shoulder, hand);
            // The gun, muzzle down and forward.
            let (g0, g1) = (p(0.06, 0.58), p(0.34, 0.44));
            draw_line(g0.x, g0.y, g1.x, g1.y, t * 0.9, color);
            draw_circle(shoulder.x, shoulder.y, t * 0.55, color);
        }
        Gait::Slide => {
            // Sat back low: the lead leg along the floor, the other folded
            // under, the free hand trailing on the floor, the gun forward.
            let (shoulder, hip) = (p(-0.12, 0.40), p(0.0, 0.12));
            draw_circle(x - 0.07 * s, floor - 0.54 * s, head, color);
            limb(shoulder, hip);
            let knee = p(0.20, 0.10);
            limb(hip, knee);
            limb(knee, p(0.40, 0.03));
            let tuck = p(0.14, 0.05);
            limb(hip, tuck);
            limb(tuck, p(-0.06, 0.02));
            limb(shoulder, p(-0.34, 0.03));
            limb(shoulder, p(0.14, 0.38));
            draw_circle(shoulder.x, shoulder.y, t * 0.55, color);
            // Speed marks off the back.
            for (k, dy) in [0.14f32, 0.26].into_iter().enumerate() {
                let (a, b) = (p(-0.46, dy), p(-0.46 + 0.1 + 0.04 * k as f32, dy));
                draw_line(a.x, a.y, b.x, b.y, (t * 0.5).max(1.0), alpha(color, 0.6));
            }
        }
        Gait::Walk | Gait::Run => icon_stance(stance, x, floor, s, color),
    }
}

/// A walk's "quiet" mark: a speaker, struck through, `s` across, centred
/// on (x, y).
pub fn icon_quiet(x: f32, y: f32, s: f32, color: Color) {
    let t = (s * 0.12).max(1.0);
    let box_h = s * 0.36;
    draw_rectangle(x - s * 0.5, y - box_h * 0.5, s * 0.22, box_h, color);
    draw_triangle(
        vec2(x - s * 0.3, y - box_h * 0.5),
        vec2(x - s * 0.3, y + box_h * 0.5),
        vec2(x + s * 0.02, y),
        color,
    );
    draw_triangle(
        vec2(x - s * 0.3, y - box_h * 0.5),
        vec2(x + s * 0.02, y - s * 0.44),
        vec2(x + s * 0.02, y),
        color,
    );
    draw_triangle(
        vec2(x - s * 0.3, y + box_h * 0.5),
        vec2(x + s * 0.02, y),
        vec2(x + s * 0.02, y + s * 0.44),
        color,
    );
    // The cross where the sound waves would be.
    let (cx, d) = (x + s * 0.3, s * 0.16);
    draw_line(cx - d, y - d, cx + d, y + d, t, color);
    draw_line(cx - d, y + d, cx + d, y - d, t, color);
}

/// A small map marker for a pickup kind.
pub fn icon_pickup(kind: PickupKind, x: f32, y: f32, s: f32, a: f32) {
    let color = alpha(pickup_color(kind), a);
    match kind {
        PickupKind::Health => icon_cross(x, y, s, color),
        PickupKind::MegaHealth => {
            draw_circle(x, y, s * 0.72, alpha(color, 0.35));
            icon_cross(x, y, s * 1.1, color);
        }
        PickupKind::Armor => icon_shield(x, y, s, color),
        PickupKind::Ammo => {
            let w = s * 0.28;
            for i in -1..=1 {
                draw_rectangle(x + i as f32 * w * 1.25 - w * 0.5, y - s * 0.45, w, s * 0.9, color);
            }
        }
        PickupKind::Weapon(_) => {
            draw_poly(x, y, 4, s * 0.62, 45.0, color);
            draw_poly(x, y, 4, s * 0.30, 45.0, Color::new(0.1, 0.1, 0.12, a));
        }
    }
}

// --------------------------------------------------------------- vignette

/// A soft-edged frame, stretched over the screen and tinted for the hurt
/// flash, low health and spawn protection. One texture, one quad per use.
pub fn vignette_texture() -> Texture2D {
    // 256 texels: at 128 the bilinear steps show as bands on a 1080p screen.
    const N: u16 = 256;
    let mut bytes = Vec::with_capacity(N as usize * N as usize * 4);
    for y in 0..N {
        for x in 0..N {
            let u = (x as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let v = (y as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            // Superellipse distance: hugs the rectangular screen edges
            // instead of a round spotlight.
            let d = (u.abs().powf(3.0) + v.abs().powf(3.0)).powf(1.0 / 3.0);
            let t = ((d - 0.66) / 0.40).clamp(0.0, 1.0);
            let a = t * t * (3.0 - 2.0 * t);
            bytes.extend_from_slice(&[255, 255, 255, (a * 255.0) as u8]);
        }
    }
    let texture = Texture2D::from_rgba8(N, N, &bytes);
    texture.set_filter(FilterMode::Linear);
    texture
}

pub fn draw_vignette(texture: &Texture2D, ui: &Ui, color: Color) {
    if color.a <= 0.003 {
        return;
    }
    draw_texture_ex(
        texture,
        0.0,
        0.0,
        color,
        DrawTextureParams {
            dest_size: Some(vec2(ui.sw, ui.sh)),
            ..Default::default()
        },
    );
}
