//! Everything in the level that moves: other players, the guns in their
//! hands, pickups and rockets.

use std::f32::consts::{FRAC_PI_2, TAU};

use macroquad::prelude::*;

use super::batch::{billboard, flat, rgba, ribbon};
use super::library::{Library, Mdl, Sprite, UNTEXTURED};
use super::optics;
use super::viewmodel::layout;
use super::world::line_width;
use super::{Batches, View};
use crate::client::effects::{pickup_color, Effects, FLASH_TIME};
use crate::client::state::{ClientState, RemotePlayer};
use crate::game::trace::clear_line;
use crate::game::weapons::aim_dir;
use crate::game::{PickupKind, Stance, Team, Weapon, EYE_HEIGHT};
use crate::protocol::ProjectileKind;
use crate::protocol::FLAG_PROTECTED;

/// Seconds a body lies still before it sinks, and how long the sinking takes.
const SINK_DELAY: f32 = 1.6;
const SINK_TIME: f32 = 1.2;
/// World scale of a held gun relative to its raw model: the Kenney blasters
/// and characters share a scale, and the characters are shrunk by about this.
const HELD_GUN: f32 = 0.27;
/// Nearer than this (in the ground plane) a player is inside the camera.
const TOO_CLOSE: f32 = 0.32;
/// Eyeball radius and hover height.
const EYE_RADIUS: f32 = 0.2;
const EYE_HOVER: f32 = 0.5;

/// Model-to-world for a player standing at (x, z) facing `yaw`: the models
/// face -Z, a yaw of `a` looks along (cos a, 0, sin a).
pub fn heading(x: f32, y: f32, z: f32, yaw: f32) -> Mat4 {
    Mat4::from_translation(vec3(x, y, z)) * Mat4::from_rotation_y(-yaw - FRAC_PI_2)
}

/// Raw-model point a weapon is held by: back and low, where the grip is.
pub fn grip_point(weapon: Weapon) -> Vec3 {
    let l = layout(weapon);
    vec3(0.0, l.min.y * 0.55, l.max.z * 0.35)
}

/// Can the camera see any of this player? Tested along three lines (centre
/// and both shoulders) so someone half round a corner still draws.
fn visible(state: &ClientState, eye: Vec3, x: f32, z: f32) -> bool {
    let from = vec2(eye.x, eye.z);
    let to = vec2(x, z);
    let side = (to - from).perp().normalize_or_zero() * 0.3;
    let maze = &state.map.maze;
    clear_line(maze, from, to)
        || clear_line(maze, from, to + side)
        || clear_line(maze, from, to - side)
}

fn team_tint(state: &ClientState, team: Team) -> Color {
    if !state.mode.has_teams() {
        return WHITE;
    }
    match team {
        Team::Red => Color::new(1.0, 0.84, 0.82, 1.0),
        Team::Blue => Color::new(0.84, 0.9, 1.0, 1.0),
        Team::None => WHITE,
    }
}

/// The colour of a team's ring, or None outside team modes.
fn team_ring(state: &ClientState, team: Team) -> Option<[f32; 3]> {
    if !state.mode.has_teams() {
        return None;
    }
    match team {
        Team::Red => Some([1.0, 0.25, 0.2]),
        Team::Blue => Some([0.25, 0.5, 1.0]),
        Team::None => None,
    }
}

/// Mark vertices emissive (`normal.w` = 1, see `shader`): full brightness
/// whatever the lighting, and they cut through the fog. Pickups are what a
/// player scans a room for, so they must never sink into the gloom.
fn glowing(vertices: &mut [macroquad::models::Vertex]) {
    for v in vertices {
        v.normal.w = 1.0;
    }
}

fn rig_size(rig: &crate::rig::HumanoidRig) -> (usize, usize) {
    rig.parts.iter().fold((0, 0), |(v, i), p| {
        (v + p.vertices.len(), i + p.indices.len())
    })
}

fn append(b: &mut Batches, mdl: &Mdl, world: Mat4, tint: Color) {
    let mesh = b.lit[mdl.tex].room(mdl.model.vertices.len(), mdl.model.indices.len());
    mdl.model.append_to(mesh, world, tint);
}

/// The sight on a held gun (see `optics::mount`): its body goes with the
/// gun, its glass into the see-through pass. `gun` is the gun model's
/// raw-units-to-world transform.
pub(super) fn optic(b: &mut Batches, lib: &Library, weapon: Weapon, gun: Mat4, tint: Color) {
    let mount = optics::mount(weapon);
    let m = &lib.optics[optics::index(mount.optic)];
    let at = gun * mount.matrix();
    let mesh = b.lit[UNTEXTURED].room(m.body.vertices.len(), m.body.indices.len());
    m.body.append_to(mesh, at, tint);
    let mesh = b.soft.room(m.glass.vertices.len(), m.glass.indices.len());
    m.glass.append_to(mesh, at, WHITE);
}

/// A scoped gun's glint is seen within this angle of its holder's aim ...
const GLINT_CONE: f32 = 0.5;
/// ... at this many screen pixels across, from the edge of the cone to dead
/// on, however far away the sniper is.
const GLINT_PIXELS: (f32, f32) = (10.0, 46.0);

/// How strongly a scope aimed along `look` glints at an eye `to_eye` away
/// from its lens, for a holder `aim` of the way into their sights: nothing
/// outside [`GLINT_CONE`] of the aim, rising to 1 aimed straight at the eye.
pub fn glint_strength(look: Vec3, to_eye: Vec3, aim: f32) -> f32 {
    let facing = look.normalize_or_zero().dot(to_eye.normalize_or_zero());
    let edge = GLINT_CONE.cos();
    let cone = ((facing - edge) / (1.0 - edge)).clamp(0.0, 1.0);
    cone * cone * aim.clamp(0.0, 1.0)
}

/// A sniper's scope catching the light: someone aiming a scoped gun shows a
/// bright flare at its front lens to whoever is in front of them, brighter
/// the more squarely they are aimed at. Screen-sized, so it gives a distant
/// sniper away too; drawn in the glow pass, so walls still hide it.
fn scope_glint(b: &mut Batches, view: &View, r: &RemotePlayer, gun: Mat4, time: f32) {
    let weapon = r.snap.weapon;
    if !weapon.spec().scoped || r.anim.aim <= 0.0 {
        return;
    }
    let lens = gun.transform_point3(optics::mount(weapon).objective());
    let to_eye = view.eye - lens;
    let distance = to_eye.length();
    let s = glint_strength(aim_dir(r.yaw, r.pitch), to_eye, r.anim.aim);
    if s <= 0.01 || distance < 0.05 {
        return;
    }
    let twinkle = 0.85 + 0.15 * (time * 23.0 + r.snap.id as f32 * 1.7).sin();
    let pixels = GLINT_PIXELS.0 + (GLINT_PIXELS.1 - GLINT_PIXELS.0) * s;
    let size = line_width(pixels, distance, view.fovy, view.screen_h) * 0.5 * twinkle;
    // Pulled toward the viewer, clear of the scope and the head behind it.
    let at = lens + to_eye / distance * 0.06;
    let mesh = b.glow.room(12, 18);
    let white = view.tone([0.92, 0.95, 1.0, 0.95 * s]);
    let blue = view.tone([0.55, 0.7, 1.0, 0.55 * s]);
    billboard(
        mesh,
        at,
        view.right,
        view.up,
        size * 2.2,
        0.0,
        Sprite::Dot.uv(),
        rgba(blue),
    );
    billboard(
        mesh,
        at,
        view.right,
        view.up,
        size * 1.6,
        time * 0.6,
        Sprite::Flare.uv(),
        rgba(white),
    );
    billboard(
        mesh,
        at,
        view.right,
        view.up,
        size * 0.45,
        0.0,
        Sprite::Dot.uv(),
        rgba(white),
    );
}

/// A glowing, see-through copy of a model over itself: spawn protection and
/// the mega health's aura. Same vertices as the solid copy, so it passes the
/// depth test exactly where the solid one was drawn.
fn shell(b: &mut Batches, mdl: &Mdl, world: Mat4, color: [f32; 4]) {
    let mesh = b
        .glow
        .room(mdl.model.vertices.len(), mdl.model.indices.len());
    let start = mesh.vertices.len();
    mdl.model.append_to(mesh, world, WHITE);
    let uv = Sprite::Solid.uv();
    let c = rgba(color);
    for v in &mut mesh.vertices[start..] {
        v.uv = vec2(uv.u0, uv.v0);
        v.color = c;
    }
}

/// Spawn protection's colour: a cold electric blue.
const PROTECT: [f32; 3] = [0.35, 0.8, 1.0];

/// How tall a protected player's rings climb: their height in the stance
/// they are easing into.
fn protected_height(anim: &crate::rig::AnimState) -> f32 {
    let ratio = |stance: Stance| stance.body_top() / Stance::Stand.body_top() - 1.0;
    let scale = 1.0
        + ratio(Stance::Crouch) * anim.crouch.clamp(0.0, 1.0)
        + ratio(Stance::Prone) * anim.prone.clamp(0.0, 1.0);
    crate::game::PLAYER_HEIGHT * scale.max(0.2)
}

/// Spawn protection, obvious at a glance and from any side: a bright ring
/// on the floor that breathes, and rings of light climbing the body from
/// the feet over the head, fading as they go.
fn protection_rings(b: &mut Batches, feet: Vec3, tall: f32, time: f32) {
    const RINGS: usize = 3;
    let mesh = b.glow.room(4 * (RINGS + 2), 6 * (RINGS + 2));
    let breathe = 0.5 + 0.5 * (time * 5.0).sin();
    let [r, g, bl] = PROTECT;
    let ring = Sprite::Ring.uv();
    let base = feet + Vec3::Y * 0.006;
    flat(mesh, base, Vec3::Y, 0.34 + 0.04 * breathe, time, ring, rgba([r, g, bl, 0.7 + 0.3 * breathe]));
    flat(mesh, base, Vec3::Y, 0.3, 0.0, Sprite::Dot.uv(), rgba([r, g, bl, 0.22]));
    for k in 0..RINGS {
        let rise = (time * 0.9 + k as f32 / RINGS as f32).fract();
        let at = feet + Vec3::Y * (rise * (tall + 0.08));
        // In quickly at the feet, out over the head.
        let a = (rise / 0.1).min(1.0) * (1.0 - rise).powf(0.7);
        let size = 0.3 - 0.06 * rise;
        flat(mesh, at, Vec3::Y, size, k as f32, ring, rgba([r, g, bl, 0.75 * a]));
    }
}

/// Tracks when each player died, so bodies can lie a moment then sink.
#[derive(Default)]
pub struct Bodies {
    died: Vec<(u32, f32)>,
}

impl Bodies {
    /// Seconds since `id` died (0 while alive).
    fn since(&mut self, id: u32, alive: bool, now: f32) -> f32 {
        let slot = self.died.iter().position(|(who, _)| *who == id);
        match (alive, slot) {
            (true, Some(i)) => {
                self.died.swap_remove(i);
                0.0
            }
            (true, None) => 0.0,
            (false, Some(i)) => now - self.died[i].1,
            (false, None) => {
                self.died.push((id, now));
                0.0
            }
        }
    }
}

pub fn players(
    b: &mut Batches,
    view: &View,
    state: &ClientState,
    effects: &Effects,
    lib: &Library,
    bodies: &mut Bodies,
    wire_eye: &[(Vec3, Vec3)],
) {
    for r in &state.remotes {
        let alive = r.snap.alive();
        let since = bodies.since(r.snap.id, alive, state.time);
        if !alive && since > SINK_DELAY + SINK_TIME {
            continue;
        }
        let at = vec3(r.x, 0.4, r.y);
        let to = at - view.eye;
        let distance = to.length();
        if distance > view.reach || (distance > 1.0 && to.dot(view.forward) < -0.3 * distance) {
            continue;
        }
        // Someone standing in the camera (players do not block each other)
        // would fill the screen from the inside: leave them out until they
        // step clear.
        if vec2(r.x - view.eye.x, r.y - view.eye.z).length() < TOO_CLOSE {
            continue;
        }
        if !visible(state, view.eye, r.x, r.y) {
            continue;
        }
        let sink = if alive {
            0.0
        } else {
            ((since - SINK_DELAY) / SINK_TIME).clamp(0.0, 1.0).powi(2) * 0.5
        };
        let flash = effects
            .flashes
            .iter()
            .find(|f| f.shooter == r.snap.id && f.age < FLASH_TIME)
            .map(|f| f.weapon);
        let protected = alive && r.snap.flags & FLAG_PROTECTED != 0;
        if view.classic {
            classic_eye(b, view, lib, r, r.anim.lift.max(0.0) - sink, wire_eye);
            continue;
        }
        let tint = team_tint(state, r.snap.team);
        let skin = lib.skins.get(r.snap.skin as usize).and_then(|s| s.as_ref());

        // Grounding: a soft contact shadow (fainter under a floating eye,
        // gone as a body sinks), and in team games a ring in team colour.
        // The rig lifts a jumping body itself (`AnimState::lift`); only the
        // eyeball, which has no rig, is raised here.
        let lift = r.anim.lift.max(0.0);
        let feet = vec3(r.x, 0.004, r.y);
        let (shadow, strength) = if skin.is_some() {
            (0.3, 0.45)
        } else {
            (0.2, 0.25)
        };
        // Mid-jump the shadow stays on the floor, tighter and fainter.
        let airborne = (1.0 - lift * 1.5).clamp(0.35, 1.0);
        let (shadow, strength) = (shadow * (0.6 + 0.4 * airborne), strength * airborne);
        let mesh = b.soft.room(4, 6);
        flat(
            mesh,
            feet,
            Vec3::Y,
            shadow,
            0.0,
            Sprite::Dot.uv(),
            rgba([0.0, 0.0, 0.0, strength * (1.0 - sink * 2.0).max(0.0)]),
        );
        if let (Some(c), true) = (team_ring(state, r.snap.team), alive) {
            let mesh = b.glow.room(4, 6);
            flat(
                mesh,
                feet + Vec3::Y * 0.004,
                Vec3::Y,
                0.3,
                0.0,
                Sprite::Ring.uv(),
                rgba([c[0], c[1], c[2], 0.55]),
            );
        }
        // Jump, crouch and prone all come in the pose.
        let body = heading(r.x, -sink, r.y, r.yaw);
        let gun_frame = match skin {
            Some(skin) => {
                let (nv, ni) = rig_size(&skin.rig);
                let mesh = b.lit[skin.tex].room(nv, ni);
                skin.rig.append_posed(mesh, body, &r.anim, tint);
                if protected {
                    let pulse = 0.5 + 0.5 * (state.time * 9.0).sin();
                    let glow = b.glow.room(nv, ni);
                    let start = glow.vertices.len();
                    skin.rig.append_posed(glow, body, &r.anim, WHITE);
                    let uv = Sprite::Solid.uv();
                    let c = rgba([PROTECT[0], PROTECT[1], PROTECT[2], 0.26 + 0.24 * pulse]);
                    for v in &mut glow.vertices[start..] {
                        v.uv = vec2(uv.u0, uv.v0);
                        v.color = c;
                    }
                }
                body * skin.rig.right_hand(&r.anim)
            }
            None => eyeball(b, lib, r, lift - sink, tint, protected, state.time),
        };
        if protected {
            let tall = protected_height(&r.anim) + lift;
            protection_rings(b, feet, tall, state.time + r.snap.id as f32 * 0.37);
        }
        let weapon = r.snap.weapon;
        let mdl = &lib.weapons[weapon.index() as usize];
        let gun = gun_frame
            * Mat4::from_scale(Vec3::splat(HELD_GUN))
            * Mat4::from_translation(-grip_point(weapon));
        append(b, mdl, gun, tint);
        optic(b, lib, weapon, gun, tint);
        if alive {
            scope_glint(b, view, r, gun, state.time);
        }
        if let Some(weapon) = flash {
            let muzzle = gun.transform_point3(layout(weapon).muzzle);
            muzzle_flash(b, view, muzzle, weapon, 0.06, state.time);
        }
    }
}

/// The classic Maze Wars look for a player: a textured eyeball, turned to
/// where they are looking. Returns the frame their gun floats in.
/// How high an eyeball floats: it ducks with its player's crouch and prone
/// blends (eased by the client, so it glides), but never into the floor.
fn eye_hover(anim: &crate::rig::AnimState) -> f32 {
    let ratio = |stance: Stance| stance.eye_height() / EYE_HEIGHT - 1.0;
    let scale = 1.0
        + ratio(Stance::Crouch) * anim.crouch.clamp(0.0, 1.0)
        + ratio(Stance::Prone) * anim.prone.clamp(0.0, 1.0);
    (EYE_HOVER * scale).max(EYE_RADIUS + 0.02)
}

/// `rise` lifts it (a jump) or, negative, sinks it (a body going away).
fn eyeball(
    b: &mut Batches,
    lib: &Library,
    r: &RemotePlayer,
    rise: f32,
    tint: Color,
    protected: bool,
    time: f32,
) -> Mat4 {
    let death = r.anim.death.clamp(0.0, 1.0);
    let bob = (time * 2.1 + r.snap.id as f32).sin() * 0.02 * (1.0 - death);
    // Dying, it drops to the floor and rolls over.
    let hover = eye_hover(&r.anim);
    let height = hover + bob - (hover - EYE_RADIUS) * death * death + rise;
    let facing = heading(r.x, height, r.y, r.yaw);
    let pitch = r.pitch * (1.0 - death) - death * 1.2;
    let orient = facing * Mat4::from_rotation_x(pitch) * Mat4::from_rotation_z(death * 1.9);
    let world = orient * Mat4::from_scale(Vec3::splat(EYE_RADIUS));
    append(b, &lib.eye, world, tint);
    if protected {
        let pulse = 0.5 + 0.5 * (time * 9.0).sin();
        shell(b, &lib.eye, world, [PROTECT[0], PROTECT[1], PROTECT[2], 0.26 + 0.24 * pulse]);
    }
    // The gun floats at its right side, aimed with the gaze.
    orient * Mat4::from_translation(vec3(EYE_RADIUS + 0.06, -0.08, -0.05))
}

fn classic_eye(
    b: &mut Batches,
    view: &View,
    lib: &Library,
    r: &RemotePlayer,
    rise: f32,
    wire: &[(Vec3, Vec3)],
) {
    let death = r.anim.death.clamp(0.0, 1.0);
    let hover = eye_hover(&r.anim);
    let height = hover - (hover - EYE_RADIUS) * death * death + rise;
    let world = heading(r.x, height, r.y, r.yaw)
        * Mat4::from_rotation_x(r.pitch * (1.0 - death))
        * Mat4::from_scale(Vec3::splat(EYE_RADIUS));
    // A black ball just inside the wires hides the far side of the sphere
    // and whatever is behind it: hidden lines stay hidden, as in 1974.
    let occluder = world * Mat4::from_scale(Vec3::splat(0.97));
    let mesh = b.lit[UNTEXTURED].room(lib.eye.model.vertices.len(), lib.eye.model.indices.len());
    lib.eye.model.append_to(mesh, occluder, BLACK);
    let beam = Sprite::Beam.uv();
    let core = rgba([view.mono[0], view.mono[1], view.mono[2], 1.0]);
    let halo = rgba([view.mono[0], view.mono[1], view.mono[2], 0.2]);
    let mesh = b.glow.room(wire.len() * 8, wire.len() * 12);
    for &(p, q) in wire {
        let (p, q) = (world.transform_point3(p), world.transform_point3(q));
        let w = line_width(2.0, (p - view.eye).length(), view.fovy, view.screen_h);
        ribbon(mesh, p, q, view.eye, (w, w), beam, core, core);
        ribbon(mesh, p, q, view.eye, (w * 4.0, w * 4.0), beam, halo, halo);
    }
}

/// A star-shaped flash with a hot core, turned to the camera.
pub fn muzzle_flash(b: &mut Batches, view: &View, at: Vec3, weapon: Weapon, size: f32, time: f32) {
    let color = match weapon {
        Weapon::Railgun => [0.75, 0.55, 1.0, 1.0],
        Weapon::Rocket => [1.0, 0.6, 0.25, 1.0],
        _ => [1.0, 0.78, 0.4, 1.0],
    };
    let color = view.tone(color);
    // A different angle every frame so consecutive flashes do not repeat.
    let angle = (time * 97.0).sin() * TAU;
    let mesh = b.glow.room(12, 18);
    billboard(
        mesh,
        at,
        view.right,
        view.up,
        size,
        angle,
        Sprite::Flare.uv(),
        rgba(color),
    );
    billboard(
        mesh,
        at,
        view.right,
        view.up,
        size * 0.55,
        -angle,
        Sprite::Dot.uv(),
        rgba(view.tone([1.0, 0.95, 0.85, 1.0])),
    );
    billboard(
        mesh,
        at,
        view.right,
        view.up,
        size * 1.6,
        0.0,
        Sprite::Dot.uv(),
        rgba([color[0], color[1], color[2], 0.35]),
    );
}

pub fn pickups(b: &mut Batches, view: &View, state: &ClientState, lib: &Library) {
    for (i, spot) in state.map.pickups.iter().enumerate() {
        let up = state.pickups.get(i).copied().unwrap_or(true);
        let (x, z) = spot.position();
        let base = vec3(x, 0.0, z);
        let distance = (base - view.eye).length();
        if distance > view.reach {
            continue;
        }
        if distance > 1.5 && (base - view.eye).dot(view.forward) < 0.0 {
            continue;
        }
        if !clear_line(&state.map.maze, vec2(view.eye.x, view.eye.z), vec2(x, z)) {
            continue;
        }
        let c = pickup_color(spot.kind);
        let phase = i as f32 * 1.7;
        let pulse = 0.5 + 0.5 * (state.time * 3.0 + phase).sin();
        let spin = state.time * 1.6 + phase;
        let hover = 0.3 + 0.035 * (state.time * 2.2 + phase).sin();

        if view.classic {
            if up {
                classic_diamond(b, view, base + Vec3::Y * hover, spin);
            }
            continue;
        }

        // The pad: a slowly turning ring and a soft pool of colour, dimmed
        // to a ghost while the pickup is away.
        let strength = if up { 0.75 + 0.25 * pulse } else { 0.12 };
        let mesh = b.glow.room(16, 24);
        flat(
            mesh,
            base + Vec3::Y * 0.012,
            Vec3::Y,
            0.36,
            spin * 0.3,
            Sprite::Ring.uv(),
            rgba([c[0], c[1], c[2], strength]),
        );
        flat(
            mesh,
            base + Vec3::Y * 0.01,
            Vec3::Y,
            0.34,
            0.0,
            Sprite::Dot.uv(),
            rgba([c[0], c[1], c[2], strength * 0.45]),
        );
        if !up {
            continue;
        }
        // A faint column of light rising off the pad.
        let top = base + Vec3::Y * 0.7;
        ribbon(
            mesh,
            base,
            top,
            view.eye,
            (0.26, 0.1),
            Sprite::Beam.uv(),
            rgba([c[0], c[1], c[2], 0.12]),
            rgba([c[0], c[1], c[2], 0.0]),
        );

        let (mdl, size) = match spot.kind {
            PickupKind::Health => (&lib.health, 0.3),
            PickupKind::MegaHealth => (&lib.health, 0.4),
            PickupKind::Armor => (&lib.armor, 0.32),
            PickupKind::Ammo => (&lib.ammo, 0.34),
            PickupKind::Weapon(w) => (&lib.weapons[w.index() as usize], 0.5),
        };
        let scale = size / mdl.size.max_element().max(1e-3);
        let world = Mat4::from_translation(base + Vec3::Y * hover)
            * Mat4::from_rotation_y(spin)
            * Mat4::from_scale(Vec3::splat(scale))
            * Mat4::from_translation(-mdl.center);
        if spot.kind == PickupKind::MegaHealth {
            // The same heart, but its own colour: drawn untextured so the
            // tint is the whole colour, not a filter over the red palette.
            let blue = Color::new(0.45 + 0.2 * pulse, 0.8 + 0.2 * pulse, 1.0, 1.0);
            let mesh = b.lit[UNTEXTURED].room(mdl.model.vertices.len(), mdl.model.indices.len());
            let start = mesh.vertices.len();
            mdl.model.append_to(mesh, world, blue);
            glowing(&mut mesh.vertices[start..]);
            shell(b, mdl, world, [0.3, 0.6, 1.0, 0.1 + 0.1 * pulse]);
        } else {
            let mesh = b.lit[mdl.tex].room(mdl.model.vertices.len(), mdl.model.indices.len());
            let start = mesh.vertices.len();
            mdl.model.append_to(mesh, world, WHITE);
            glowing(&mut mesh.vertices[start..]);
        }
    }
}

/// A spinning wire octahedron: a pickup in the 1974 view.
fn classic_diamond(b: &mut Batches, view: &View, at: Vec3, spin: f32) {
    let r = 0.13;
    let (s, c) = spin.sin_cos();
    let ring = [
        vec3(c, 0.0, s),
        vec3(-s, 0.0, c),
        vec3(-c, 0.0, -s),
        vec3(s, 0.0, -c),
    ]
    .map(|p| at + p * r);
    let (top, bottom) = (at + Vec3::Y * r * 1.4, at - Vec3::Y * r * 1.4);
    let beam = Sprite::Beam.uv();
    let core = rgba([view.mono[0], view.mono[1], view.mono[2], 1.0]);
    let w = line_width(2.0, (at - view.eye).length(), view.fovy, view.screen_h);
    let mesh = b.glow.room(12 * 4, 12 * 6);
    for i in 0..4 {
        let (p, q) = (ring[i], ring[(i + 1) % 4]);
        ribbon(mesh, p, q, view.eye, (w, w), beam, core, core);
        ribbon(mesh, p, top, view.eye, (w, w), beam, core, core);
        ribbon(mesh, p, bottom, view.eye, (w, w), beam, core, core);
    }
}

/// Tumble angles of grenades in flight, keyed by projectile id, so each
/// one spins while it moves and lies still once it has rolled to a stop.
#[derive(Default)]
pub struct Tumbles {
    spins: Vec<(u32, Vec3, f32, bool)>,
}

impl Tumbles {
    /// This grenade's angle now, advanced by how far it moved.
    fn advance(&mut self, id: u32, pos: Vec3) -> f32 {
        match self.spins.iter_mut().find(|s| s.0 == id) {
            Some(spin) => {
                // About a turn per 15 cm travelled: fast in the air, slowing
                // as it rolls, still at rest.
                spin.2 += (pos - spin.1).length() * 40.0;
                spin.1 = pos;
                spin.3 = true;
                spin.2
            }
            None => {
                self.spins.push((id, pos, id as f32 * 1.3, true));
                id as f32 * 1.3
            }
        }
    }

    /// Forget grenades that were not seen this frame.
    fn sweep(&mut self) {
        self.spins.retain(|s| s.3);
        for spin in &mut self.spins {
            spin.3 = false;
        }
    }
}

/// Grenade model scale: the Kenney grenade is 0.24 tall, the thrown one
/// collides as a 0.06-radius ball.
const GRENADE_SCALE: f32 = 0.62;

fn grenade(b: &mut Batches, view: &View, lib: &Library, at: Vec3, dir: Vec3, spin: f32, time: f32) {
    if !view.classic {
        let mdl = &lib.projectile;
        // Tumbling end over end about an axis across its flight.
        let axis = dir.cross(Vec3::Y).normalize_or(Vec3::X);
        let world = Mat4::from_translation(at)
            * Mat4::from_quat(Quat::from_axis_angle(axis, spin))
            * Mat4::from_scale(Vec3::splat(GRENADE_SCALE))
            * Mat4::from_translation(-mdl.center);
        append(b, mdl, world, WHITE);
    }
    // The fuse: a red telltale blinking a few times a second.
    let blink = if (time * 5.0).fract() < 0.5 {
        1.0
    } else {
        0.25
    };
    let near = ((at - view.eye).length() / 0.8).clamp(0.2, 1.0);
    let mesh = b.glow.room(8, 12);
    let hot = view.tone([1.0, 0.25, 0.1, blink * near]);
    billboard(
        mesh,
        at + Vec3::Y * 0.05,
        view.right,
        view.up,
        0.025,
        0.0,
        Sprite::Dot.uv(),
        rgba(hot),
    );
    billboard(
        mesh,
        at + Vec3::Y * 0.05,
        view.right,
        view.up,
        0.08,
        0.0,
        Sprite::Dot.uv(),
        rgba([hot[0], hot[1], hot[2], 0.25 * blink * near]),
    );
}

pub fn rockets(
    b: &mut Batches,
    view: &View,
    state: &ClientState,
    lib: &Library,
    tumbles: &mut Tumbles,
) {
    for rocket in &state.rockets {
        let dir = rocket.dir.normalize_or(Vec3::X);
        // Inside the camera (just thrown, or flying through the viewer) a
        // projectile would fill the screen with its underside.
        if (rocket.pos - view.eye).length() < 0.35 {
            continue;
        }
        if rocket.kind == ProjectileKind::Grenade {
            let spin = tumbles.advance(rocket.id, rocket.pos);
            grenade(b, view, lib, rocket.pos, dir, spin, state.time);
            continue;
        }
        let tail = rocket.pos - dir * 0.14;
        let flicker = 0.85 + 0.15 * (state.time * 60.0 + rocket.id as f32).sin();
        if !view.classic {
            let mdl = &lib.projectile;
            let world = Mat4::from_translation(rocket.pos)
                * Mat4::from_quat(Quat::from_rotation_arc(Vec3::Y, dir))
                * Mat4::from_scale(Vec3::splat(1.1))
                * Mat4::from_translation(-mdl.center);
            append(b, mdl, world, WHITE);
        }
        // The motor: a hot white core in an orange flare, dimmed as it
        // passes the lens so a near miss does not white out the screen.
        let near = ((tail - view.eye).length() / 1.2).clamp(0.15, 1.0);
        let flicker = flicker * near;
        let mesh = b.glow.room(12, 18);
        let hot = view.tone([1.0, 0.9, 0.7, near]);
        let fire = view.tone([1.0, 0.5, 0.15, 0.8 * flicker]);
        billboard(
            mesh,
            tail,
            view.right,
            view.up,
            0.07,
            0.0,
            Sprite::Dot.uv(),
            rgba(hot),
        );
        billboard(
            mesh,
            tail,
            view.right,
            view.up,
            0.22 * flicker,
            state.time * 13.0,
            Sprite::Flare.uv(),
            rgba(fire),
        );
        billboard(
            mesh,
            tail,
            view.right,
            view.up,
            0.4,
            0.0,
            Sprite::Dot.uv(),
            rgba([fire[0], fire[1], fire[2], 0.25]),
        );
    }
    tumbles.sweep();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_glints_at_whoever_it_is_aimed_at() {
        let look = aim_dir(0.3, 0.0);
        // Straight down the barrel, fully aimed: as bright as it gets.
        assert!((glint_strength(look, look * 7.0, 1.0) - 1.0).abs() < 1e-5);
        // Brighter the more squarely aimed, and with the sights further up.
        let off = |angle: f32| glint_strength(look, aim_dir(0.3 + angle, 0.0), 1.0);
        assert!(off(0.1) > off(0.3) && off(0.3) > 0.0);
        assert!(glint_strength(look, look, 0.5) < glint_strength(look, look, 1.0));
        // Nothing outside the cone, from the side or from behind, or while
        // not aiming at all.
        assert_eq!(off(GLINT_CONE + 0.01), 0.0);
        assert_eq!(glint_strength(look, -look, 1.0), 0.0);
        assert_eq!(glint_strength(look, look, 0.0), 0.0);
    }
}
