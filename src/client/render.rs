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
mod shader;
pub mod viewmodel;
mod world;

use macroquad::models::draw_mesh;
use macroquad::prelude::*;

use crate::client::effects::{Effects, FLASH_TIME};
use crate::client::settings::Settings;
use crate::client::state::ClientState;
use crate::game::weapons::aim_dir;
use crate::game::{Map, Theme};
use crate::protocol::ProjectileKind;

use actors::{Bodies, Tumbles};
use batch::{billboard, rgba, ribbon, Batch};
use library::{Library, Sprite};
use shader::{Atmosphere, Materials, PointLight, MAX_LIGHTS};
use viewmodel::{angle_delta, camera_frame, layout, view_pose, wobble, Sway, SWAY_LIMIT};
use world::World;

pub use viewmodel::muzzle_point;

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
    last_yaw: f32,
    last_pitch: f32,
    last_time: f32,
    /// When the local player died, for the death camera.
    died_at: Option<f32>,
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
            last_yaw: 0.0,
            last_pitch: 0.0,
            last_time: 0.0,
            died_at: None,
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

        // ---- camera: bob, shake, and a fall to the floor on death
        let shake = effects.shake();
        let mut eye = me.eye();
        let mut yaw = me.yaw;
        let mut pitch = me.pitch;
        let mut roll = 0.0;
        if me.alive {
            self.died_at = None;
            let s = me.speed.clamp(0.0, 1.0);
            eye.y -= me.walk_phase.sin().powi(2) * 0.009 * s;
            roll += me.walk_phase.sin() * 0.004 * s;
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

        let fovy = settings.fov.to_radians();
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
        if !classic && me.alive {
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
        };
        let k = 1.0 - (-dt * 10.0).exp();
        self.sway.yaw += (target.yaw - self.sway.yaw) * k;
        self.sway.pitch += (target.pitch - self.sway.pitch) * k;
    }

    fn viewmodel(&mut self, state: &ClientState, eye: Vec3, yaw: f32, pitch: f32, view: &View) {
        let me = &state.me;
        let mdl = &self.lib.weapons[me.weapon.index() as usize];
        let pose = camera_frame(eye, yaw, pitch) * view_pose(me, self.sway, state.time);
        let mesh =
            self.batches.lit[mdl.tex].room(mdl.model.vertices.len(), mdl.model.indices.len());
        mdl.model.append_to(mesh, pose, WHITE);
        if me.since_fire < FLASH_TIME {
            let muzzle = pose.transform_point3(layout(me.weapon).muzzle);
            let size = match me.weapon {
                crate::game::Weapon::Shotgun | crate::game::Weapon::Rocket => 0.03,
                _ => 0.022,
            };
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
                (size * 0.8, 0.002),
                Sprite::Beam.uv(),
                hot,
                cold,
            );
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
