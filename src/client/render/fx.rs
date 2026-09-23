//! Turning the effect records into geometry: particles, tracers, rail beams,
//! explosions and decals. All of it lands in two batches on the one sprite
//! sheet, so every effect on screen costs two draw calls between them.

use std::f32::consts::TAU;

use macroquad::prelude::*;

use super::batch::{billboard, flat, flat_rect, rgba, ribbon};
use super::library::Sprite;
use super::{Batches, View};
use crate::client::effects::{DecalKind, Effects, ParticleKind, BURN_COOL, EXPLOSION_LIFE};

/// How much of a rail beam's length carries the spiral. Past this the fog
/// has swallowed it anyway.
const SPIRAL_REACH: f32 = 24.0;
/// Helix turns per unit of beam length.
const SPIRAL_TURNS: f32 = 1.6;

/// 0 right at the lens, 1 from `far` out: sprites fade as they reach the
/// camera instead of filling the screen.
fn near_fade(view: &View, at: Vec3, near: f32, far: f32) -> f32 {
    let d = (at - view.eye).length();
    let t = ((d - near) / (far - near)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

pub fn effects(b: &mut Batches, view: &View, fx: &Effects, order: &mut Vec<(f32, u16)>) {
    decals(b, view, fx);
    smoke(b, view, fx, order);
    glows(b, view, fx);
    tracers(b, view, fx);
    beams(b, view, fx);
    explosions(b, view, fx);
}

/// Holes, burns and blast marks: one quad each in the soft batch (they
/// share the sheet with the smoke, so all of them are one draw call), plus a
/// glow while they are still hot.
fn decals(b: &mut Batches, view: &View, fx: &Effects) {
    for d in &fx.decals {
        if (d.pos - view.eye).length_squared() > view.reach * view.reach {
            continue;
        }
        let at = d.pos + d.normal * 0.003;
        let fade = d.opacity();
        let (sprite, half) = match d.kind {
            DecalKind::Hole => (Sprite::Hole, (d.size, d.size)),
            DecalKind::Burn => (Sprite::Scorch, (d.size * d.stretch, d.size)),
            DecalKind::Scorch => (Sprite::Scorch, (d.size, d.size)),
        };
        let mesh = b.soft.room(4, 6);
        flat_rect(
            mesh,
            at,
            d.normal,
            half,
            d.angle,
            sprite.uv(),
            rgba(view.tone([1.0, 1.0, 1.0, fade])),
        );

        // Still hot: holes and blast marks glow ember-orange for a moment;
        // the rail burn glows cyan-white and takes longer to cool.
        let (heat, color, grow) = match d.kind {
            DecalKind::Hole => (1.0 - d.age / 0.35, [1.0, 0.5, 0.15], 0.9),
            DecalKind::Scorch => (1.0 - d.age / 0.9, [1.0, 0.45, 0.1], 0.6),
            DecalKind::Burn => {
                let k = 1.0 - d.age / BURN_COOL;
                // White-hot, to cyan, to a deep blue as it dies.
                (k, [0.35 + 0.6 * k * k, 0.75 + 0.25 * k, 1.0], 1.25)
            }
        };
        if heat > 0.0 {
            let glow = view.tone([color[0], color[1], color[2], heat * heat]);
            let mesh = b.glow.room(8, 12);
            let lift = at + d.normal * 0.001;
            flat_rect(
                mesh,
                lift,
                d.normal,
                (half.0 * grow, half.1 * grow),
                d.angle,
                Sprite::Dot.uv(),
                rgba(glow),
            );
            if d.kind == DecalKind::Burn {
                let core = view.tone([1.0, 1.0, 1.0, heat * heat * heat]);
                flat_rect(
                    mesh,
                    lift,
                    d.normal,
                    (half.0 * 0.8, half.1 * 0.35),
                    d.angle,
                    Sprite::Dot.uv(),
                    rgba(core),
                );
            }
        }
    }
}

/// Smoke is alpha-blended, so it is drawn back to front; the sort reuses
/// one buffer and only indexes, so nothing moves or allocates.
fn smoke(b: &mut Batches, view: &View, fx: &Effects, order: &mut Vec<(f32, u16)>) {
    order.clear();
    for (i, p) in fx.particles.iter().enumerate() {
        if p.kind == ParticleKind::Smoke {
            let depth = (p.pos - view.eye).dot(view.forward);
            if depth > -0.5 {
                order.push((depth, i as u16));
            }
        }
    }
    order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
    let particles = fx.particles.as_slice();
    for &(_, i) in order.iter() {
        let p = &particles[i as usize];
        let mut c = view.tone(p.current_color());
        c[3] *= near_fade(view, p.pos, 0.2, 1.2) * if view.classic { 0.4 } else { 1.0 };
        let mesh = b.soft.room(4, 6);
        billboard(
            mesh,
            p.pos,
            view.right,
            view.up,
            p.current_size(),
            p.angle,
            Sprite::Smoke.uv(),
            rgba(c),
        );
    }
}

fn glows(b: &mut Batches, view: &View, fx: &Effects) {
    for p in &fx.particles {
        let mut c = view.tone(p.current_color());
        c[3] *= near_fade(view, p.pos, 0.05, 0.5);
        match p.kind {
            ParticleKind::Glow => {
                let mesh = b.glow.room(4, 6);
                billboard(
                    mesh,
                    p.pos,
                    view.right,
                    view.up,
                    p.current_size(),
                    p.angle,
                    Sprite::Dot.uv(),
                    rgba(c),
                );
            }
            ParticleKind::Spark => {
                // Stretched along its motion: a short streak reads as speed.
                let tail = p.pos - p.vel * 0.035;
                let w = p.current_size() * 2.0;
                let mesh = b.glow.room(4, 6);
                let tail_c = rgba([c[0], c[1], c[2], 0.0]);
                ribbon(
                    mesh,
                    tail,
                    p.pos,
                    view.eye,
                    (w * 0.4, w),
                    Sprite::Beam.uv(),
                    tail_c,
                    rgba(c),
                );
            }
            ParticleKind::Smoke => {}
        }
    }
}

fn tracers(b: &mut Batches, view: &View, fx: &Effects) {
    let beam = Sprite::Beam.uv();
    for t in &fx.tracers {
        let c = view.tone(t.color);
        let trail = t.trail_alpha();
        if trail > 0.0 {
            let mesh = b.glow.room(4, 6);
            let faint = rgba([c[0], c[1], c[2], trail * 0.6]);
            ribbon(
                mesh,
                t.start,
                t.end,
                view.eye,
                (t.width * 1.5, t.width * 1.5),
                beam,
                faint,
                faint,
            );
        }
        let Some((tail, head)) = t.streak() else {
            continue;
        };
        let mesh = b.glow.room(8, 12);
        // A hot white-ish core that tapers to a fading tail, inside a wider
        // coloured glow.
        let head_c = rgba([1.0, 1.0, 0.95, c[3]]);
        let tail_c = rgba([c[0], c[1], c[2], 0.0]);
        ribbon(
            mesh,
            tail,
            head,
            view.eye,
            (t.width * 0.3, t.width),
            beam,
            tail_c,
            head_c,
        );
        let glow_head = rgba([c[0], c[1], c[2], c[3] * 0.4]);
        ribbon(
            mesh,
            tail,
            head,
            view.eye,
            (t.width * 1.2, t.width * 4.0),
            beam,
            tail_c,
            glow_head,
        );
    }
}

fn beams(b: &mut Batches, view: &View, fx: &Effects) {
    let sprite = Sprite::Beam.uv();
    for beam in &fx.beams {
        let t = (beam.age / beam.life).clamp(0.0, 1.0);
        let fade = (1.0 - t) * (1.0 - t);
        let along = beam.end - beam.start;
        let length = along.length();
        if length < 1e-3 {
            continue;
        }
        let dir = along / length;

        // Core: white-hot and thin, burning out fast. Glow: violet, widening
        // as it dissipates.
        let core_fade = (1.0 - t * 2.5).max(0.0);
        let core = rgba(view.tone([0.95, 0.9, 1.0, core_fade]));
        let glow = rgba(view.tone([0.55, 0.3, 1.0, 0.5 * fade]));
        let wide = 0.03 + 0.1 * t;
        let mesh = b.glow.room(8, 12);
        ribbon(
            mesh,
            beam.start,
            beam.end,
            view.eye,
            (0.008, 0.02),
            sprite,
            core,
            core,
        );
        ribbon(
            mesh,
            beam.start,
            beam.end,
            view.eye,
            (wide * 0.6, wide),
            sprite,
            glow,
            glow,
        );

        // The spiral: a helix around the beam that loosens as it fades.
        let helper = if dir.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let side = dir.cross(helper).normalize();
        let up = side.cross(dir);
        let radius = 0.018 + 0.07 * t;
        let reach = length.min(SPIRAL_REACH);
        let step = 0.025;
        let segments = (reach / step) as usize;
        let color_a = rgba(view.tone([0.4, 0.75, 1.0, 0.85 * fade]));
        let color_b = rgba(view.tone([0.8, 0.4, 1.0, 0.85 * fade]));
        let point = |s: f32| {
            let a = beam.phase + s * SPIRAL_TURNS * TAU + beam.age * 6.0;
            beam.start + dir * s + (side * a.cos() + up * a.sin()) * radius
        };
        let width = 0.012 * (1.0 - 0.5 * t);
        let mesh = b.glow.room(segments * 4, segments * 6);
        let mut prev = point(0.0);
        for i in 1..=segments {
            let s = i as f32 * step;
            // Skip the stretch right at the muzzle: from the shooter's eye it
            // would be a blur across the screen.
            let next = point(s);
            // A beam grazing the camera would draw its helix huge across the
            // screen, so the coils nearest the lens fade out.
            let near = near_fade(view, next, 0.15, 0.9);
            if s > 0.25 && near > 0.0 {
                let mut color = if i % 2 == 0 { color_a } else { color_b };
                color[3] = (color[3] as f32 * near) as u8;
                ribbon(
                    mesh,
                    prev,
                    next,
                    view.eye,
                    (width, width),
                    sprite,
                    color,
                    color,
                );
            }
            prev = next;
        }
    }
}

fn explosions(b: &mut Batches, view: &View, fx: &Effects) {
    for e in &fx.explosions {
        let t = (e.age / EXPLOSION_LIFE).clamp(0.0, 1.0);
        // A blast in your face should not paint the whole screen white.
        let near = near_fade(view, e.pos, 0.4, 2.0).max(0.25);
        let tone = |c: [f32; 4]| {
            let c = view.tone(c);
            [c[0], c[1], c[2], c[3] * near]
        };
        let mesh = b.glow.room(40, 60);
        // Flash: a white-hot core that blooms and dies in a fifth of a second.
        let flash = (1.0 - t * 4.0).max(0.0);
        if flash > 0.0 {
            let c = tone([1.0, 0.92, 0.75, flash]);
            billboard(
                mesh,
                e.pos,
                view.right,
                view.up,
                0.25 + 0.9 * t,
                0.0,
                Sprite::Dot.uv(),
                rgba(c),
            );
        }
        // Fireball: several lumpy, turning layers, so it boils instead of
        // reading as one flat disc. Each layer cools from yellow to deep red.
        let heat = (1.0 - t).powf(1.6);
        for (k, (offset, spin, scale)) in [
            (vec3(0.0, 0.0, 0.0), 1.7, 1.0),
            (vec3(0.12, 0.08, -0.05), -2.3, 0.75),
            (vec3(-0.1, 0.14, 0.08), 2.9, 0.7),
            (vec3(0.03, -0.06, 0.12), -1.3, 0.8),
        ]
        .into_iter()
        .enumerate()
        {
            let swell = 0.25 + 0.75 * t.sqrt();
            let at = e.pos + offset * (0.5 + 2.0 * t) + Vec3::Y * 0.25 * t;
            let c = tone([
                1.0,
                0.35 + 0.5 * heat,
                0.1 + 0.2 * heat,
                heat * (0.9 - 0.12 * k as f32),
            ]);
            billboard(
                mesh,
                at,
                view.right,
                view.up,
                0.55 * scale * swell,
                e.age * spin + k as f32,
                Sprite::Smoke.uv(),
                rgba(c),
            );
        }
        // Shockwave: a fast thin ring, gone before the fire is.
        let ring = (1.0 - t * 2.2).max(0.0);
        if ring > 0.0 {
            let c = tone([1.0, 0.8, 0.6, ring * 0.55]);
            billboard(
                mesh,
                e.pos,
                view.right,
                view.up,
                0.2 + 1.8 * t.sqrt(),
                0.0,
                Sprite::Ring.uv(),
                rgba(c),
            );
            // ...and a second one skimming the floor.
            if e.pos.y < 0.8 {
                let ground = vec3(e.pos.x, 0.02, e.pos.z);
                let c = tone([1.0, 0.65, 0.35, ring * 0.6]);
                flat(
                    mesh,
                    ground,
                    Vec3::Y,
                    0.2 + 2.2 * t.sqrt(),
                    0.0,
                    Sprite::Ring.uv(),
                    rgba(c),
                );
            }
        }
    }
}
