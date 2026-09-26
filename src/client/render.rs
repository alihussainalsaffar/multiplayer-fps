//! The 3D view: the maze, everyone in it, the gun in your hands and every
//! effect, drawn from the local player's eye.
//!
//! One frame is: build every moving thing into per-texture batches on the
//! CPU (players, guns, pickups, rockets, the viewmodel, then the effects),
//! pick the lights that matter, and submit it all in three passes - solid
//! (lit, fogged), soft (smoke and decals, alpha-blended) and glow (additive).
//! That is one draw call per texture in view plus two, whatever is going on.
//!
//! Submodules: `library` loads the art, `world` builds the static level,
//! `actors` the players/pickups/rockets, `viewmodel` places the held gun,
//! `fx` draws the effect records, `batch` holds the vertex buffers and the
//! quad helpers, `shader` the three materials.

mod actors;
mod batch;
mod fx;
mod library;
pub mod optics;
mod shader;
pub mod viewmodel;
mod world;

use macroquad::models::{draw_mesh, Mesh};
use macroquad::prelude::*;

use crate::client::effects::{Effects, FLASH_TIME};
use crate::client::settings::Settings;
use crate::client::state::ClientState;
use crate::game::mount::MountSide;
use crate::game::weapons::aim_dir;
use crate::game::{Map, Theme};
use crate::mesh3d::Model;
use crate::protocol::ProjectileKind;

use actors::{Bodies, Tumbles};
use batch::{billboard, rgba, ribbon, Batch};
use library::{Library, Sprite};
use shader::{Atmosphere, Materials, PointLight, MAX_LIGHTS};
use viewmodel::{
    aim_blend, angle_delta, camera_frame, gait_blends, held_pose, hidden, layout, lens, wobble, Sway,
    SWAY_LIMIT, melee_arc,
};

pub use optics::{reticle, Reticle};
use world::World;

pub use viewmodel::muzzle_point;

/// Stamp a viewmodel part into `mesh` at `pose`, lit as at `lit_pose` when
/// `squeezed` (the zoom lens bends normals; see `viewmodel::lens`).
fn append_lit(mesh: &mut Mesh, model: &Model, pose: Mat4, lit_pose: Mat4, squeezed: bool) {
    let start = mesh.vertices.len();
    model.append_to(mesh, pose, WHITE);
    if squeezed {
        for (drawn, source) in mesh.vertices[start..].iter_mut().zip(&model.vertices) {
            let n = lit_pose.transform_vector3(source.normal.truncate());
            drawn.normal = n.extend(source.normal.w);
        }
    }
}

/// Widening of the field of view at a full sprint and as a slide starts,
/// radians.
const SPRINT_FOV: f32 = 6.0 * std::f32::consts::PI / 180.0;
const SLIDE_FOV: f32 = 8.0 * std::f32::consts::PI / 180.0;
/// How far the head leans into a mount's edge, radians (about 1.7 degrees).
pub const MOUNT_LEAN: f32 = 0.03;
/// How far a melee strike carries the camera forward, tiles.
pub const MELEE_PUSH: f32 = 0.05;

/// How far the camera rolls over on a slide, radians.
const SLIDE_ROLL: f32 = 3.5 * std::f32::consts::PI / 180.0;
/// A landing at this falling speed (m/s) or faster dips the view fully ...
const LANDING_HARD: f32 = 4.5;
/// ... by this much.
const LANDING_DIP: f32 = 0.03;

/// How much wider than the hip field of view speed makes it right now,
/// radians: a sprint's blend, plus a slide's kick, strongest as it starts
/// and dying away with it.
pub fn fov_kick(me: &crate::client::state::LocalPlayer) -> f32 {
    SPRINT_FOV * me.sprint.clamp(0.0, 1.0) + SLIDE_FOV * me.slide.clamp(0.0, 1.0)
}

/// How far a landing has the eye dipped: down fast, back up slower.
fn landing_dip((since, strength): (f32, f32)) -> f32 {
    if since > 1.0 {
        return 0.0;
    }
    LANDING_DIP * strength * (1.0 - (-since * 40.0).exp()) * (-since * 7.0).exp()
}

/// The colour everything takes in the 1974 view: phosphor green.
const PHOSPHOR: [f32; 3] = [0.35, 1.0, 0.45];
const Z_NEAR: f32 = 0.008;

/// This frame's vertex batches: one per texture for solid things, plus the
/// soft and glow batches on the effects sheet.
pub(crate) struct Batches {
    pub lit: Vec<Batch>,
    pub glow: Batch,
    pub soft: Batch,
}

impl Batches {
    fn clear(&mut self) {
        for batch in &mut self.lit {
            batch.clear();
        }
        self.glow.clear();
        self.soft.clear();
    }
}

/// The camera, as the geometry builders need it.
pub(crate) struct View {
    pub eye: Vec3,
    pub forward: Vec3,
    pub right: Vec3,
    pub up: Vec3,
    pub fovy: f32,
    pub screen_h: f32,
    /// Nothing further than this is drawn: the fog has it.
    pub reach: f32,
    pub classic: bool,
    pub mono: [f32; 3],
}

impl View {
    /// An effect colour as this view shows it: itself, or phosphor green in
    /// the 1974 mode.
    pub fn tone(&self, c: [f32; 4]) -> [f32; 4] {
        if !self.classic {
            return c;
        }
        let lum = (0.3 * c[0] + 0.59 * c[1] + 0.11 * c[2]).min(1.0);
        let k = 0.45 + 0.55 * lum;
        [self.mono[0] * k, self.mono[1] * k, self.mono[2] * k, c[3]]
    }
}

pub struct Renderer {
    lib: Library,
    world: World,
    materials: Option<Materials>,
    batches: Batches,
    bodies: Bodies,
    tumbles: Tumbles,
    wire_eye: Vec<(Vec3, Vec3)>,
    /// Light candidates this frame, reused.
    lights: Vec<(f32, PointLight)>,
    chosen: Vec<PointLight>,
    /// Smoke draw order, reused.
    order: Vec<(f32, u16)>,
    sway: Sway,
    /// The spring the sights settle on: position and speed, in aim-blend
    /// units, and the blend it last followed.
    aim_spring: (f32, f32),
    last_aim: f32,
    last_yaw: f32,
    last_pitch: f32,
    last_time: f32,
    /// When the local player died, for the death camera.
    died_at: Option<f32>,
    /// The field of view's widening for speed, radians, eased.
    fov_kick: f32,
    /// A landing's dip: seconds since the feet came down and how hard (0..1),
    /// and what the fall looked like the frame before.
    landing: (f32, f32),
    last_lift: f32,
    last_fall_speed: f32,
    theme: Theme,
}

impl Renderer {
    /// Load everything the map needs (theme textures, character skins,
    /// weapons, pickups, props), falling back to generated art for anything
    /// missing.
    pub async fn load(map: &Map, _settings: &Settings) -> Renderer {
        let mut kinds: Vec<String> = Vec::new();
        for prop in &map.props {
            if !kinds.contains(&prop.kind) {
                kinds.push(prop.kind.clone());
            }
        }
        let lib = Library::load(map.theme, &kinds).await;
        let world = World::build(map, &lib);
        let atlas = lib.texture_of(lib.atlas);
        let batches = Batches {
            lit: lib.textures.iter().map(|t| Batch::new(t.clone())).collect(),
            glow: Batch::new(atlas.clone()),
            soft: Batch::new(atlas),
        };
        Renderer {
            lib,
            world,
            materials: Materials::load(),
            batches,
            bodies: Bodies::default(),
            tumbles: Tumbles::default(),
            wire_eye: world::wire_eye(),
            lights: Vec::with_capacity(64),
            chosen: Vec::with_capacity(MAX_LIGHTS),
            order: Vec::with_capacity(crate::client::effects::MAX_PARTICLES),
            sway: Sway::default(),
            aim_spring: (0.0, 0.0),
            last_aim: 0.0,
            last_yaw: 0.0,
            last_pitch: 0.0,
            last_time: 0.0,
            died_at: None,
            fov_kick: 0.0,
            landing: (10.0, 0.0),
            last_lift: 0.0,
            last_fall_speed: 0.0,
            theme: map.theme,
        }
    }

    /// Vertices submitted last frame, for diagnostics.
    pub fn vertex_count(&self) -> usize {
        self.batches
            .lit
            .iter()
            .map(Batch::vertex_count)
            .sum::<usize>()
            + self.batches.glow.vertex_count()
            + self.batches.soft.vertex_count()
    }

    /// Draw the 3D world for this frame from the local player's eye,
    /// including the first-person weapon. Sets its own Camera3D and restores
    /// the default camera before returning, so the HUD can draw straight
    /// after.
    pub fn draw(&mut self, state: &ClientState, effects: &Effects, settings: &Settings) {
        let classic = settings.classic_render;
        // The mood of the level this renderer was loaded for (its textures
        // and props are that theme's).
        let pal = world::palette(self.theme, classic);
        let me = &state.me;
        let t = state.time;
        let dt = (t - self.last_time).clamp(1e-4, 0.1);
        self.last_time = t;
        self.update_sway(me.yaw, me.pitch, dt);
        self.update_settle(aim_blend(me), dt);

        // ---- camera: bob, shake, and a fall to the floor on death
        let shake = effects.shake();
        let mut eye = me.eye();
        let mut yaw = me.yaw;
        let mut pitch = me.pitch;
        let mut roll = 0.0;
        let (sprint, slide) = gait_blends(me);
        self.update_landing(me, dt);
        if me.alive {
            self.died_at = None;
            // The head bobs with the stride, harder at a sprint, not at
            // all on a slide.
            let s = me.speed.clamp(0.0, 1.0) * (1.0 + 0.7 * sprint) * (1.0 - slide);
            eye.y -= me.walk_phase.sin().powi(2) * 0.009 * s;
            roll += me.walk_phase.sin() * 0.004 * s;
            // Leaning back onto one hip on a slide.
            roll -= SLIDE_ROLL * slide;
            eye.y -= landing_dip(self.landing);
            // Braced on a mount, the head leans a touch into the edge
            // (positive roll leans right).
            let lean = match me.mounted {
                Some(MountSide::Left) => -1.0,
                Some(MountSide::Right) => 1.0,
                None => 0.0,
            };
            roll += lean * MOUNT_LEAN * me.mount.clamp(0.0, 1.0);
            // A melee strike carries the head forward with it.
            eye += aim_dir(yaw, 0.0) * MELEE_PUSH * melee_arc(me.melee);
        } else {
            let since = t - *self.died_at.get_or_insert(t);
            let fall = (since / 0.6).clamp(0.0, 1.0);
            let fall = 1.0 - (1.0 - fall) * (1.0 - fall);
            eye.y -= (eye.y - 0.14) * fall;
            roll += 0.45 * fall;
            pitch += 0.25 * fall;
        }
        if shake > 0.0 {
            yaw += wobble(t * 19.0, 1.0) * 0.03 * shake;
            pitch += wobble(t * 23.0, 2.0) * 0.025 * shake;
            roll += wobble(t * 17.0, 3.0) * 0.05 * shake;
            // Small enough that the viewmodel stays clear of the walls.
            eye += vec3(
                wobble(t * 29.0, 4.0),
                wobble(t * 31.0, 5.0),
                wobble(t * 27.0, 6.0),
            ) * 0.012
                * shake;
        }
        let forward = aim_dir(yaw, pitch);
        let right = forward.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(forward);
        let (sr, cr) = roll.sin_cos();
        let (right, up) = (right * cr - up * sr, up * cr + right * sr);

        // Aiming down the sights narrows the view by the weapon's zoom. The
        // world, the 1974 vectors and every screen-constant line width take
        // the narrowed angle; the viewmodel undoes it (`viewmodel::lens`).
        //
        // Speed widens it: a little at a sprint, more as a slide kicks off,
        // eased, and only at the hip. The kick widens the hip field of view
        // and the zoom then narrows that, so aimed the view is exactly the
        // weapon's magnification of whatever the hip view is.
        let kick = if me.alive { fov_kick(me) } else { 0.0 };
        // Quick to widen, slower to settle back.
        let rate = if kick > self.fov_kick { 18.0 } else { 7.0 };
        self.fov_kick += (kick - self.fov_kick) * (1.0 - (-dt * rate).exp());
        let hip_fov = settings.fov.to_radians() + self.fov_kick * (1.0 - aim_blend(me));
        let fovy = me.zoomed_fov(hip_fov);
        let reach = if classic { 40.0 } else { pal.fog_end + 1.0 };
        clear_background(pal.clear);
        set_camera(&Camera3D {
            position: eye,
            target: eye + forward,
            up,
            fovy,
            z_near: Z_NEAR,
            z_far: reach + 2.0,
            ..Default::default()
        });

        let view = View {
            eye,
            forward,
            right,
            up,
            fovy,
            screen_h: screen_height(),
            reach,
            classic,
            mono: PHOSPHOR,
        };

        // ---- build this frame's geometry
        self.batches.clear();
        let b = &mut self.batches;
        actors::players(
            b,
            &view,
            state,
            effects,
            &self.lib,
            &mut self.bodies,
            &self.wire_eye,
        );
        actors::pickups(b, &view, state, &self.lib);
        actors::rockets(b, &view, state, &self.lib, &mut self.tumbles);
        if !classic && me.alive && !hidden(me) {
            self.viewmodel(state, eye, yaw, pitch, &view);
        }
        let b = &mut self.batches;
        if classic {
            world::classic_lines(
                &self.world.edges,
                &mut b.glow,
                eye,
                forward,
                fovy,
                view.screen_h,
                PHOSPHOR,
                reach,
            );
        } else {
            self.flames(&view, t);
        }
        fx::effects(&mut self.batches, &view, effects, &mut self.order);
        self.pick_lights(state, effects, &view, t);

        // ---- submit
        let air = Atmosphere {
            camera: eye,
            fog_color: pal.fog,
            fog_start: pal.fog_start,
            fog_end: pal.fog_end,
            fog_max: pal.fog_max,
            ambient: pal.ambient,
            headlamp: pal.headlamp,
            headlamp_radius: pal.headlamp_radius,
        };
        let materials = self.materials.as_ref();
        if let Some(m) = materials {
            m.use_lit(&air, &self.chosen);
        }
        if classic {
            draw_mesh(&self.world.black_walls);
        } else {
            self.world.draw_solid();
        }
        for batch in &self.batches.lit {
            batch.draw();
        }
        if let Some(m) = materials {
            m.begin_translucent();
            m.use_soft(&air);
        }
        self.batches.soft.draw();
        if let Some(m) = materials {
            m.use_glow(&air);
        }
        if !classic {
            if let Some(trims) = &self.world.trims {
                trims.draw();
            }
        }
        self.batches.glow.draw();
        if let Some(m) = materials {
            m.end_translucent();
        }
        gl_use_default_material();
        set_default_camera();
    }

    /// Notice the feet coming down from a jump or a fall, and how fast.
    fn update_landing(&mut self, me: &crate::client::state::LocalPlayer, dt: f32) {
        let airborne = self.last_lift > 0.0;
        if airborne && me.lift <= 0.0 && me.alive {
            self.landing = (0.0, (self.last_fall_speed / LANDING_HARD).clamp(0.15, 1.0));
        } else {
            self.landing.0 += dt;
        }
        self.last_lift = me.lift;
        // The speed going down, as last seen in the air.
        if me.lift > 0.0 {
            self.last_fall_speed = (-me.vertical_speed).max(0.0);
        }
    }

    /// The gun trails a fast turn and settles back: sway follows the turn
    /// rate, smoothed.
    fn update_sway(&mut self, yaw: f32, pitch: f32, dt: f32) {
        let yaw_rate = angle_delta(yaw, self.last_yaw) / dt;
        let pitch_rate = (pitch - self.last_pitch) / dt;
        self.last_yaw = yaw;
        self.last_pitch = pitch;
        let target = Sway {
            yaw: (yaw_rate * 0.012).clamp(-SWAY_LIMIT, SWAY_LIMIT),
            pitch: (-pitch_rate * 0.012).clamp(-SWAY_LIMIT, SWAY_LIMIT),
            ..Sway::default()
        };
        let k = 1.0 - (-dt * 10.0).exp();
        self.sway.yaw += (target.yaw - self.sway.yaw) * k;
        self.sway.pitch += (target.pitch - self.sway.pitch) * k;
    }

    /// The sights arriving and leaving: a lightly damped spring follows the
    /// aim blend, and how far it runs past is the settle; the blend's own
    /// rate, smoothed, is the tilt.
    fn update_settle(&mut self, aim: f32, dt: f32) {
        const STIFFNESS: f32 = 24.0;
        const DAMPING: f32 = 0.38;
        // Small fixed steps: a long frame must not blow the spring up.
        let steps = (dt / (1.0 / 240.0)).ceil().max(1.0);
        let h = dt / steps;
        let (mut x, mut v) = self.aim_spring;
        for _ in 0..steps as usize {
            let a = STIFFNESS * STIFFNESS * (aim - x) - 2.0 * DAMPING * STIFFNESS * v;
            v += a * h;
            x += v * h;
        }
        self.aim_spring = (x, v);
        let rate = (aim - self.last_aim) / dt;
        self.last_aim = aim;
        let k = 1.0 - (-dt * 18.0).exp();
        self.sway.tilt += (rate - self.sway.tilt) * k;
        self.sway.settle = x - aim;
    }

    fn viewmodel(&mut self, state: &ClientState, eye: Vec3, yaw: f32, pitch: f32, view: &View) {
        let me = &state.me;
        let mdl = &self.lib.weapons[me.weapon.index() as usize];
        let frame = camera_frame(eye, yaw, pitch);
        let held = held_pose(me, self.sway, state.time);
        // Drawn through the lens that undoes the zoom, so the gun keeps its
        // size on screen; lit as it really is, so its shading does not
        // change as the squeeze does.
        let drawn = lens(me) * held;
        let pose = frame * drawn;
        let lit_pose = frame * held;
        let mesh =
            self.batches.lit[mdl.tex].room(mdl.model.vertices.len(), mdl.model.indices.len());
        append_lit(mesh, &mdl.model, pose, lit_pose, me.aim > 0.0);

        // The sight on the rail: body with the gun, glass see-through, and
        // the glowing reticle inside it.
        let mount = optics::mount(me.weapon);
        let optic = &self.lib.optics[optics::index(mount.optic)];
        let on_rail = mount.matrix();
        let mesh = self.batches.lit[library::UNTEXTURED]
            .room(optic.body.vertices.len(), optic.body.indices.len());
        append_lit(mesh, &optic.body, pose * on_rail, lit_pose * on_rail, me.aim > 0.0);
        let mesh = self
            .batches
            .soft
            .room(optic.glass.vertices.len(), optic.glass.indices.len());
        optic.glass.append_to(mesh, pose * on_rail, WHITE);
        if let Some(dot) = reticle(&mount, drawn) {
            self.reticle(&mount, &dot, frame, me.zoom(), view);
        }

        if me.since_fire < FLASH_TIME {
            let muzzle = pose.transform_point3(layout(me.weapon).muzzle);
            // World-sized sprites are magnified by the zoom; shrink them by
            // it so the flash stays the gun's size too.
            let unzoom = 1.0 / me.zoom().max(1.0);
            let size = match me.weapon {
                crate::game::Weapon::Shotgun | crate::game::Weapon::Rocket => 0.03,
                _ => 0.022,
            } * unzoom;
            actors::muzzle_flash(&mut self.batches, view, muzzle, me.weapon, size, state.time);
            // A short spike of flame out along the barrel gives it direction.
            let aim = pose
                .transform_vector3(Vec3::NEG_Z)
                .normalize_or(view.forward);
            let mesh = self.batches.glow.room(4, 6);
            let hot = rgba([1.0, 0.8, 0.45, 0.8]);
            let cold = rgba([1.0, 0.5, 0.2, 0.0]);
            ribbon(
                mesh,
                muzzle,
                muzzle + aim * 0.05,
                eye,
                (size * 0.8, 0.002 * unzoom),
                Sprite::Beam.uv(),
                hot,
                cold,
            );
        }
    }

    /// The glowing reticle of a red dot or holographic sight, where
    /// `optics::reticle` found it: emissive and additive (so neither lights
    /// nor fog touch it), and depth-tested, so the housing still hides it at
    /// the edge of the window. Sized in screen terms, whatever the zoom.
    fn reticle(&mut self, mount: &optics::Mount, dot: &Reticle, frame: Mat4, zoom: f32, view: &View) {
        let at = frame.transform_point3(dot.at);
        // Radians on screen to world units at this distance, undoing the zoom.
        let angle = |radians: f32| radians * dot.distance / zoom.max(1.0);
        let a = dot.strength;
        let mesh = self.batches.glow.room(16, 24);
        let (right, up) = (view.right, view.up);
        let core = rgba([1.0, 0.55, 0.45, a]);
        let red = rgba([1.0, 0.1, 0.05, 0.75 * a]);
        let halo = rgba([1.0, 0.08, 0.04, 0.3 * a]);
        match mount.optic {
            optics::Optic::Holo => {
                // The ring and its centre dot.
                billboard(mesh, at, right, up, angle(0.034), 0.0, Sprite::Ring.uv(), red);
                billboard(mesh, at, right, up, angle(0.04), 0.0, Sprite::Ring.uv(), halo);
                billboard(mesh, at, right, up, angle(0.004), 0.0, Sprite::Dot.uv(), core);
                billboard(mesh, at, right, up, angle(0.009), 0.0, Sprite::Dot.uv(), halo);
            }
            _ => {
                billboard(mesh, at, right, up, angle(0.006), 0.0, Sprite::Dot.uv(), core);
                billboard(mesh, at, right, up, angle(0.011), 0.0, Sprite::Dot.uv(), red);
                billboard(mesh, at, right, up, angle(0.024), 0.0, Sprite::Dot.uv(), halo);
            }
        }
    }

    /// Fire on braziers, candle glow in lanterns, beacon lamps.
    fn flames(&mut self, view: &View, t: f32) {
        for light in &self.world.prop_lights {
            if (light.flame - view.eye).length_squared() > view.reach * view.reach {
                continue;
            }
            let flicker = 0.85 + 0.15 * wobble(t * 11.0, light.seed);
            let mesh = self.batches.glow.room(8, 12);
            let c = [
                light.color.x / 2.0,
                light.color.y / 2.0,
                light.color.z / 2.0,
                0.55 * flicker,
            ];
            billboard(
                mesh,
                light.flame,
                view.right,
                view.up,
                light.flame_size * 1.8 * flicker,
                0.0,
                Sprite::Dot.uv(),
                rgba(c),
            );
            billboard(
                mesh,
                light.flame,
                view.right,
                view.up,
                light.flame_size * 0.6,
                t * 2.0 + light.seed,
                Sprite::Dot.uv(),
                rgba([1.0, 0.85, 0.6, 0.6 * flicker]),
            );
        }
    }

    /// The lights worth a shader slot: brightest and nearest first.
    fn pick_lights(&mut self, state: &ClientState, effects: &Effects, view: &View, t: f32) {
        self.lights.clear();
        let reach = view.reach;
        let eye = view.eye;
        let offer = |lights: &mut Vec<(f32, PointLight)>, light: PointLight| {
            let distance = (light.pos - eye).length();
            if distance - light.radius > reach {
                return;
            }
            let power = light.color.max_element() * light.radius;
            lights.push((power / (1.0 + distance * 0.5), light));
        };
        for l in &effects.lights {
            offer(
                &mut self.lights,
                PointLight {
                    pos: l.pos,
                    radius: l.radius,
                    color: l.color * l.strength(),
                },
            );
        }
        for r in state
            .rockets
            .iter()
            .filter(|r| r.kind == ProjectileKind::Rocket)
        {
            let flicker = 0.85 + 0.15 * (t * 50.0 + r.id as f32).sin();
            offer(
                &mut self.lights,
                PointLight {
                    pos: r.pos,
                    radius: 2.6,
                    color: vec3(2.0, 1.0, 0.35) * flicker,
                },
            );
        }
        if !view.classic {
            for p in &self.world.prop_lights {
                let flicker = 0.82 + 0.18 * wobble(t * 9.0, p.seed);
                offer(
                    &mut self.lights,
                    PointLight {
                        pos: p.pos,
                        radius: p.radius,
                        color: p.color * flicker,
                    },
                );
            }
        }
        self.lights.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        self.chosen.clear();
        self.chosen
            .extend(self.lights.iter().take(MAX_LIGHTS).map(|(_, l)| *l));
        if view.classic {
            // The vector view has nothing to light.
            self.chosen.clear();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::state::LocalPlayer;

    #[test]
    fn speed_widens_the_view_a_sprint_a_little_and_a_slide_start_more() {
        let mut me = LocalPlayer::new(1.5, 1.5);
        assert_eq!(fov_kick(&me), 0.0);
        me.sprint = 1.0;
        let sprint = fov_kick(&me).to_degrees();
        assert!((sprint - 6.0).abs() < 0.01, "sprint kick {sprint}");
        me.sprint = 0.0;
        me.slide = 1.0;
        let start = fov_kick(&me).to_degrees();
        me.slide = 0.3;
        let late = fov_kick(&me).to_degrees();
        assert!((start - 8.0).abs() < 0.01 && late < start * 0.5, "slide kick {start} then {late}");
    }

    #[test]
    fn a_landing_dips_the_eye_quickly_and_brings_it_back() {
        let dip = |since: f32| landing_dip((since, 1.0));
        assert!(dip(0.0).abs() < 1e-6, "no jump at the moment of landing");
        let (lo, t) = (0..100)
            .map(|k| (dip(k as f32 * 0.01), k as f32 * 0.01))
            .fold((0.0, 0.0), |best, x| if x.0 > best.0 { x } else { best });
        assert!(lo > 0.012 && lo <= LANDING_DIP, "dips {lo}");
        assert!(t < 0.15, "deepest at {t} s");
        assert!(dip(0.8) < 0.002 && dip(2.0) == 0.0);
        // Softer landings dip less.
        assert!(landing_dip((t, 0.3)) < lo * 0.5);
    }
}
