//! The sights on the guns: an open red dot, a holographic sight and a rifle
//! scope, from `assets/models/optics/` (CC0; see its MANIFEST.md), with
//! simple built-in stand-ins should the files be missing.
//!
//! Each optic is measured in metres, re-centred so that its sight axis runs
//! along -Z through the origin (the files put y = 0 at the bottom of the
//! clamp; [`asset`] says how high the axis is). A weapon's [`Mount`] says
//! where on its top rail the axis sits, in the gun's raw model units, and
//! how many raw units a metre is, so the optic rides every transform the
//! gun does - viewmodel and third person.
//!
//! What an optic is drawn from:
//! * `body`: solid, lit like the gun.
//! * `glass`: faintly tinted, see-through panes, drawn with the soft
//!   (alpha-blended) pass. Their UVs point at the solid white cell of the
//!   effects sheet, whose texture that pass samples.
//! * [`Spec::window`]: where the lens is, for placing the glowing reticle.
//!   The file's own `reticle` group is left out: the renderer draws an
//!   emissive one that fog and lighting cannot dull.

use macroquad::models::Vertex;
use macroquad::prelude::*;

use crate::game::Weapon;
use crate::mesh3d::Model;

/// Which sight a gun carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Optic {
    /// A small tube with a round window and a red dot: pistol and SMG.
    RedDot,
    /// A hooded rectangular window with a ring and a dot: shotgun, rocket.
    Holo,
    /// The rail gun's own scope tube, given glass at both ends. The scope
    /// overlay does the aiming; this is what the gun (and a sniper seen
    /// from the front) shows.
    Scope,
}

/// Where an optic sits on a gun, in the gun's raw model units.
#[derive(Clone, Copy, Debug)]
pub struct Mount {
    pub optic: Optic,
    /// The optic's origin: on its sight axis, halfway along its length.
    pub at: Vec3,
    /// Raw gun units per metre of optic.
    pub size: f32,
}

impl Mount {
    /// Optic metres to the gun's raw model units.
    pub fn matrix(&self) -> Mat4 {
        Mat4::from_translation(self.at) * Mat4::from_scale(Vec3::splat(self.size))
    }

    /// The rear of the sight axis (where the eye looks in), raw gun units.
    pub fn eyepiece(&self) -> Vec3 {
        self.at + vec3(0.0, 0.0, spec(self.optic).rear * self.size)
    }

    /// The optic's bounds in raw gun units.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        let s = spec(self.optic);
        (self.at + s.min * self.size, self.at + s.max * self.size)
    }

    /// The window the reticle shows in, raw gun units: its centre and its
    /// half extents across (x) and up (y).
    pub fn window(&self) -> (Vec3, Vec2) {
        let s = spec(self.optic);
        (self.at + s.window * self.size, s.window_half * self.size)
    }

    /// The front lens (where a scope glints), raw gun units.
    pub fn objective(&self) -> Vec3 {
        self.at + vec3(0.0, 0.0, spec(self.optic).front * self.size)
    }
}

/// The sight each gun carries and where it sits: on the highest flat of the
/// top rail (see the profiles in `render::viewmodel::layout`), the bottom of
/// its clamp resting on it. The optics are real-sized and the blasters are
/// toys at various scales, so each gets its own size: large enough to read
/// in the hand, small enough not to swamp the gun.
pub fn mount(weapon: Weapon) -> Mount {
    let on_rail = |optic: Optic, top: f32, z: f32, size: f32| Mount {
        optic,
        at: vec3(0.0, top - spec(optic).min.y * size, z),
        size,
    };
    match weapon {
        Weapon::Pistol => on_rail(Optic::RedDot, 0.167, -0.02, 3.4),
        Weapon::Smg => on_rail(Optic::RedDot, 0.165, 0.0, 3.4),
        Weapon::Shotgun => on_rail(Optic::Holo, 0.181, 0.0, 3.0),
        Weapon::Rocket => on_rail(Optic::Holo, 0.137, 0.14, 3.0),
        // Over the model's own scope tube (axis at y 0.1825, z -0.06..0.26),
        // which it sleeves.
        Weapon::Railgun => Mount {
            optic: Optic::Scope,
            at: vec3(0.0, 0.1825, 0.1),
            size: 1.5,
        },
    }
}

/// The measurements of one optic, in metres about its sight axis (from the
/// optics MANIFEST.md, re-centred).
#[derive(Clone, Copy, Debug)]
pub struct Spec {
    pub min: Vec3,
    pub max: Vec3,
    /// The front (objective) and rear (eyepiece) of the sight axis, z.
    pub front: f32,
    pub rear: f32,
    /// The window: its centre and half extents.
    pub window: Vec3,
    pub window_half: Vec2,
}

pub fn spec(optic: Optic) -> Spec {
    match optic {
        Optic::RedDot => Spec {
            min: vec3(-0.0341, -0.0288, -0.0285),
            max: vec3(0.0277, 0.0130, 0.0285),
            front: -0.0285,
            rear: 0.0285,
            window: vec3(0.0, -0.0004, -0.0162),
            window_half: vec2(0.0146, 0.0099),
        },
        Optic::Holo => Spec {
            min: vec3(-0.0305, -0.0452, -0.0381),
            max: vec3(0.0165, 0.0136, 0.0381),
            front: -0.0381,
            rear: 0.0381,
            window: vec3(0.0, -0.0009, 0.0130),
            window_half: vec2(0.0119, 0.0108),
        },
        Optic::Scope => Spec {
            min: vec3(-0.0274, -0.0421, -0.15),
            max: vec3(0.0270, 0.0285, 0.15),
            front: -0.1230,
            rear: 0.1377,
            window: vec3(0.0, 0.0, -0.1230),
            window_half: vec2(0.0202, 0.0202),
        },
    }
}

/// The file (under `assets/models/optics/`, without `.obj`) for an optic,
/// and how high its sight axis stands above the bottom of its clamp.
pub fn asset(optic: Optic) -> (&'static str, f32) {
    match optic {
        Optic::RedDot => ("red-dot", 0.0288),
        Optic::Holo => ("holographic", 0.0452),
        Optic::Scope => ("sniper-scope", 0.0421),
    }
}

/// One optic's geometry, in metres about its sight axis.
pub struct OpticModel {
    pub optic: Optic,
    pub body: Model,
    pub glass: Model,
}

/// Where an optic sits in the library's array of them.
pub fn index(optic: Optic) -> usize {
    match optic {
        Optic::RedDot => 0,
        Optic::Holo => 1,
        Optic::Scope => 2,
    }
}

/// All three optics in [`index`] order.
pub const ALL: [Optic; 3] = [Optic::RedDot, Optic::Holo, Optic::Scope];

/// The glass tint for an optic: a cool, faint coat on the reflex sights, a
/// deeper blue on the scope's objective.
fn glass_tint(optic: Optic) -> [f32; 4] {
    match optic {
        Optic::RedDot => [0.6, 0.85, 1.0, 0.14],
        Optic::Holo => [0.5, 1.0, 0.85, 0.12],
        Optic::Scope => [0.35, 0.5, 1.0, 0.55],
    }
}

/// An optic from its file's groups (`obj::load_groups`): the `body` as it
/// is, the `lens` re-tinted see-through, the `reticle` left out. None if
/// the file has no body.
pub fn from_groups(
    optic: Optic,
    groups: Vec<crate::obj::Group>,
    glass_uv: Vec2,
) -> Option<OpticModel> {
    let (_, axis) = asset(optic);
    let centre = |mut model: Model| {
        for v in &mut model.vertices {
            v.position.y -= axis;
        }
        model
    };
    let mut body = None;
    let mut glass = Model::new();
    for group in groups {
        match group.name.as_str() {
            "body" => body = Some(centre(group.model)),
            "lens" => glass = centre(group.model),
            _ => {}
        }
    }
    let tint = glass_tint(optic).map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8);
    for v in &mut glass.vertices {
        v.color = tint;
        v.uv = glass_uv;
    }
    Some(OpticModel {
        optic,
        body: body?,
        glass,
    })
}

const GUNMETAL: Color = Color::new(0.15, 0.16, 0.18, 1.0);
const TRIM: Color = Color::new(0.30, 0.31, 0.34, 1.0);
const RAIL: Color = Color::new(0.10, 0.10, 0.11, 1.0);

/// A built-in stand-in for an optic whose file will not load: a small tube
/// or a hooded window from boxes, sized to sit inside the real one's bounds
/// (and its window), or for the scope just glass at both ends of the tube
/// the rail gun already has. `glass_uv` is a texel of solid white on the
/// sheet the soft pass samples.
pub fn build(optic: Optic, glass_uv: Vec2) -> OpticModel {
    let mut body = Model::new();
    let mut glass = Model::new();
    let tint = glass_tint(optic);
    // Modelled with a window of about 1 unit, then scaled to metres.
    let scale = match optic {
        Optic::RedDot => {
            ring_tube(&mut body, 1.05, 1.4, -0.6, 0.6, 12, GUNMETAL);
            cuboid(
                &mut body,
                vec3(0.0, -1.55, 0.0),
                vec3(1.8, 0.7, 1.3),
                GUNMETAL,
            );
            cuboid(&mut body, vec3(0.0, -1.8, 0.0), vec3(2.3, 0.2, 1.1), RAIL);
            // Turrets: elevation on top, windage on the right.
            cuboid(&mut body, vec3(0.0, 1.5, 0.05), vec3(0.7, 0.35, 0.6), TRIM);
            cuboid(&mut body, vec3(1.5, 0.0, 0.05), vec3(0.35, 0.7, 0.6), TRIM);
            disc(&mut glass, vec3(0.0, 0.0, -0.45), 1.06, 12, tint, glass_uv);
            0.0076
        }
        Optic::Holo => {
            let (w, h, t) = (1.1, 0.9, 0.3);
            let (z0, z1) = (-0.75, 0.75);
            let len = z1 - z0;
            let mid = (z0 + z1) * 0.5;
            cuboid(
                &mut body,
                vec3(0.0, h + t * 0.5, mid),
                vec3(2.0 * (w + t), t, len),
                GUNMETAL,
            );
            for side in [-1.0, 1.0] {
                cuboid(
                    &mut body,
                    vec3(side * (w + t * 0.5), 0.0, mid),
                    vec3(t, 2.0 * h, len),
                    GUNMETAL,
                );
            }
            cuboid(
                &mut body,
                vec3(0.0, -1.4, 0.1),
                vec3(2.8, 1.0, 1.7),
                GUNMETAL,
            );
            cuboid(&mut body, vec3(0.0, -1.8, 0.1), vec3(2.8, 0.2, 1.3), RAIL);
            cuboid(
                &mut body,
                vec3(-0.5, -1.2, 0.9),
                vec3(0.45, 0.35, 0.12),
                TRIM,
            );
            cuboid(
                &mut body,
                vec3(0.5, -1.2, 0.9),
                vec3(0.45, 0.35, 0.12),
                TRIM,
            );
            pane(&mut glass, vec3(0.0, 0.0, 0.0), vec2(w, h), tint, glass_uv);
            0.0106
        }
        Optic::Scope => {
            let s = spec(optic);
            disc(
                &mut glass,
                vec3(0.0, 0.0, s.front),
                s.window_half.x,
                12,
                tint,
                glass_uv,
            );
            disc(
                &mut glass,
                vec3(0.0, 0.0, s.rear),
                0.0127,
                12,
                [0.08, 0.1, 0.2, 0.75],
                glass_uv,
            );
            1.0
        }
    };
    for v in body.vertices.iter_mut().chain(glass.vertices.iter_mut()) {
        v.position *= scale;
    }
    // The holographic's window sits where the real one's does.
    if optic == Optic::Holo {
        for v in &mut glass.vertices {
            v.position.z += spec(optic).window.z;
        }
    }
    OpticModel { optic, body, glass }
}

/// A vertex with a colour lit by a fixed key light (like the generated
/// models) and its normal set for the world shader.
fn vertex(p: Vec3, normal: Vec3, color: Color, uv: Vec2) -> Vertex {
    let light = vec3(0.35, 0.86, 0.37).normalize();
    let k = 0.62 + 0.38 * normal.dot(light).max(0.0);
    Vertex {
        position: p,
        uv,
        color: [
            (color.r * k * 255.0) as u8,
            (color.g * k * 255.0) as u8,
            (color.b * k * 255.0) as u8,
            (color.a * 255.0) as u8,
        ],
        normal: normal.extend(0.0),
    }
}

fn quad(model: &mut Model, corners: [Vec3; 4], normal: Vec3, color: Color, uv: Vec2) {
    let base = model.vertices.len() as u16;
    for c in corners {
        model.vertices.push(vertex(c, normal, color, uv));
    }
    model
        .indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// An axis-aligned box.
fn cuboid(model: &mut Model, centre: Vec3, size: Vec3, color: Color) {
    let h = size * 0.5;
    let p = |x: f32, y: f32, z: f32| centre + vec3(x * h.x, y * h.y, z * h.z);
    let faces: [(Vec3, [Vec3; 4]); 6] = [
        (
            Vec3::X,
            [
                p(1., 1., 1.),
                p(1., -1., 1.),
                p(1., -1., -1.),
                p(1., 1., -1.),
            ],
        ),
        (
            Vec3::NEG_X,
            [
                p(-1., 1., -1.),
                p(-1., -1., -1.),
                p(-1., -1., 1.),
                p(-1., 1., 1.),
            ],
        ),
        (
            Vec3::Y,
            [
                p(-1., 1., -1.),
                p(-1., 1., 1.),
                p(1., 1., 1.),
                p(1., 1., -1.),
            ],
        ),
        (
            Vec3::NEG_Y,
            [
                p(-1., -1., 1.),
                p(-1., -1., -1.),
                p(1., -1., -1.),
                p(1., -1., 1.),
            ],
        ),
        (
            Vec3::Z,
            [
                p(-1., 1., 1.),
                p(-1., -1., 1.),
                p(1., -1., 1.),
                p(1., 1., 1.),
            ],
        ),
        (
            Vec3::NEG_Z,
            [
                p(1., 1., -1.),
                p(1., -1., -1.),
                p(-1., -1., -1.),
                p(-1., 1., -1.),
            ],
        ),
    ];
    for (normal, corners) in faces {
        quad(model, corners, normal, color, Vec2::ZERO);
    }
}

/// A point on a ring of `sides` about the Z axis. The polygon is turned half
/// a side so a flat sits at the bottom, where the base meets it.
fn around(radius: f32, side: usize, sides: usize, z: f32) -> Vec3 {
    let a = (side as f32 + 0.5) / sides as f32 * std::f32::consts::TAU;
    vec3(a.cos() * radius, a.sin() * radius, z)
}

/// A thick-walled tube along Z: outer and inner walls and both end rings.
fn ring_tube(
    model: &mut Model,
    inner: f32,
    outer: f32,
    z0: f32,
    z1: f32,
    sides: usize,
    color: Color,
) {
    for s in 0..sides {
        let n = s + 1;
        let mid = around(1.0, s, sides, 0.0) + around(1.0, n, sides, 0.0);
        let out = mid.normalize_or_zero();
        quad(
            model,
            [
                around(outer, s, sides, z0),
                around(outer, n, sides, z0),
                around(outer, n, sides, z1),
                around(outer, s, sides, z1),
            ],
            out,
            color,
            Vec2::ZERO,
        );
        quad(
            model,
            [
                around(inner, s, sides, z1),
                around(inner, n, sides, z1),
                around(inner, n, sides, z0),
                around(inner, s, sides, z0),
            ],
            -out,
            dim(color, 0.6),
            Vec2::ZERO,
        );
        for (z, normal) in [(z0, Vec3::NEG_Z), (z1, Vec3::Z)] {
            quad(
                model,
                [
                    around(inner, s, sides, z),
                    around(outer, s, sides, z),
                    around(outer, n, sides, z),
                    around(inner, n, sides, z),
                ],
                normal,
                color,
                Vec2::ZERO,
            );
        }
    }
}

fn dim(c: Color, k: f32) -> Color {
    Color::new(c.r * k, c.g * k, c.b * k, c.a)
}

/// A flat round pane facing along Z.
fn disc(model: &mut Model, centre: Vec3, radius: f32, sides: usize, rgba: [f32; 4], uv: Vec2) {
    let color = Color::new(rgba[0], rgba[1], rgba[2], rgba[3]);
    let base = model.vertices.len() as u16;
    model.vertices.push(glass_vertex(centre, color, uv));
    for s in 0..sides {
        model.vertices.push(glass_vertex(
            centre + around(radius, s, sides, 0.0),
            color,
            uv,
        ));
    }
    for s in 0..sides as u16 {
        let next = (s + 1) % sides as u16;
        model
            .indices
            .extend_from_slice(&[base, base + 1 + s, base + 1 + next]);
    }
}

/// A flat rectangular pane facing along Z.
fn pane(model: &mut Model, centre: Vec3, half: Vec2, rgba: [f32; 4], uv: Vec2) {
    let color = Color::new(rgba[0], rgba[1], rgba[2], rgba[3]);
    let base = model.vertices.len() as u16;
    for (x, y) in [(-1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (1.0, 1.0)] {
        let p = centre + vec3(x * half.x, y * half.y, 0.0);
        model.vertices.push(glass_vertex(p, color, uv));
    }
    model
        .indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

fn glass_vertex(p: Vec3, color: Color, uv: Vec2) -> Vertex {
    Vertex {
        position: p,
        uv,
        color: [color.r, color.g, color.b, color.a].map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8),
        normal: Vec3::Z.extend(0.0),
    }
}

/// Where a collimated reticle shows, in view space (the camera at the
/// origin looking down -Z).
#[derive(Clone, Copy, Debug)]
pub struct Reticle {
    /// On the window's plane, where the eye sees the dot.
    pub at: Vec3,
    /// How far that is from the eye.
    pub distance: f32,
    /// 0..1: fades out toward the edge of the window, and is gone when the
    /// eye is not behind the sight at all.
    pub strength: f32,
}

/// Find a red dot's or holographic's reticle for a gun at `pose` (raw gun
/// units to view space). A real one is collimated: the dot is seen along
/// the sight's own axis, at infinity, wherever the eye is behind the glass.
/// So it is placed where the ray from the eye along the gun's axis crosses
/// the window - fully aimed that is dead ahead, the aim point - and only
/// while that ray passes through the window. None for a scope, or when the
/// eye is off to the side.
pub fn reticle(mount: &Mount, pose: Mat4) -> Option<Reticle> {
    if mount.optic == Optic::Scope {
        return None;
    }
    let to_optic = pose * mount.matrix();
    let s = spec(mount.optic);
    let axis = to_optic.transform_vector3(Vec3::NEG_Z).normalize_or_zero();
    let window = to_optic.transform_point3(s.window);
    let distance = window.dot(axis);
    if distance <= 0.0 {
        return None;
    }
    let at = axis * distance;
    // Back into optic units to measure against the window.
    let local = to_optic.inverse().transform_point3(at) - s.window;
    let edge = (local.x.abs() / s.window_half.x).max(local.y.abs() / s.window_half.y);
    let strength = 1.0 - ((edge - 0.55) / 0.4).clamp(0.0, 1.0);
    let strength = strength * strength * (3.0 - 2.0 * strength);
    (strength > 0.0).then_some(Reticle {
        at,
        distance,
        strength,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::weapons::ALL_WEAPONS;

    fn inside(p: Vec3, s: &Spec) -> bool {
        p.cmpge(s.min - 1e-4).all() && p.cmple(s.max + 1e-4).all()
    }

    #[test]
    fn the_built_in_optics_fit_inside_the_real_ones() {
        for optic in ALL {
            let m = build(optic, Vec2::ZERO);
            let s = spec(optic);
            for v in m.body.vertices.iter().chain(&m.glass.vertices) {
                assert!(
                    inside(v.position, &s),
                    "{optic:?} vertex {} outside",
                    v.position
                );
            }
            // The middle of the window is clear.
            for v in &m.body.vertices {
                let off = (v.position - s.window).truncate().length();
                assert!(
                    off > s.window_half.y * 0.5,
                    "{optic:?} body in the window at {}",
                    v.position
                );
            }
            assert!(!m.glass.vertices.is_empty(), "{optic:?} has no glass");
            assert!(
                m.glass.vertices.iter().all(|v| v.color[3] < 200),
                "{optic:?} glass is opaque"
            );
        }
    }

    #[test]
    fn the_optic_files_load_on_their_sight_axis() {
        let files = [
            (
                Optic::RedDot,
                include_str!("../../../assets/models/optics/red-dot.obj"),
                include_str!("../../../assets/models/optics/red-dot.mtl"),
            ),
            (
                Optic::Holo,
                include_str!("../../../assets/models/optics/holographic.obj"),
                include_str!("../../../assets/models/optics/holographic.mtl"),
            ),
            (
                Optic::Scope,
                include_str!("../../../assets/models/optics/sniper-scope.obj"),
                include_str!("../../../assets/models/optics/sniper-scope.mtl"),
            ),
        ];
        for (optic, obj, mtl) in files {
            let groups = crate::obj::load_groups(obj, Some(mtl)).expect("parses");
            let m = from_groups(optic, groups, vec2(0.5, 0.5)).expect("has a body");
            let s = spec(optic);
            for v in m.body.vertices.iter().chain(&m.glass.vertices) {
                assert!(
                    inside(v.position, &s),
                    "{optic:?} vertex {} outside",
                    v.position
                );
            }
            // The glass is see-through and on the sheet's solid texel; the
            // model's own reticle is not drawn.
            assert!(!m.glass.vertices.is_empty(), "{optic:?}");
            assert!(m
                .glass
                .vertices
                .iter()
                .all(|v| v.color[3] < 200 && v.uv == vec2(0.5, 0.5)));
            // The window straddles the axis.
            let (lo, hi) = m.glass.vertices.iter().fold(
                (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                |(lo, hi), v| (lo.min(v.position), hi.max(v.position)),
            );
            assert!(
                lo.x < 0.0 && hi.x > 0.0 && lo.y < 0.0 && hi.y > 0.0,
                "{optic:?} glass {lo} {hi}"
            );
        }
    }

    #[test]
    fn each_gun_gets_its_sight_resting_on_its_rail() {
        use Optic::*;
        let want = [RedDot, RedDot, Holo, Scope, Holo];
        for (weapon, optic) in ALL_WEAPONS.into_iter().zip(want) {
            let m = mount(weapon);
            assert_eq!(m.optic, optic, "{weapon:?}");
            let (lo, hi) = m.bounds();
            // On the gun's centre line (give or take a side knob), above its
            // middle, the eyepiece behind the objective.
            assert!(lo.x < 0.0 && hi.x > 0.0, "{weapon:?}");
            assert!(m.at.y > 0.1 && lo.y > 0.0, "{weapon:?}");
            assert!(m.eyepiece().z > m.objective().z, "{weapon:?}");
        }
    }
}
