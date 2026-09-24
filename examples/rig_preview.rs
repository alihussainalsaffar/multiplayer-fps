//! A look at the character rig's stances, with no game around it.
//!
//! Poses a row of Kenney characters - standing, crouched, crouch-walking,
//! prone, crawling, jumping, sprinting, sliding, sprinting into a slide and
//! back up, a sprint with the sights up (the sights win), and dead from
//! prone, then aiming down the sights standing, crouched and prone, and one
//! bringing the sights up and down -
//! each holding a gun (with its optic) where `HumanoidRig::right_hand` says, and draws the gameplay hitbox for each
//! stance over it (the body cylinder and the head sphere from
//! `game::trace`), so the pose can be checked against what a shot hits.
//! The top half is a side view (the hitboxes read as boxes and circles), the
//! bottom half a three-quarter view.
//!
//! ```text
//! cargo run --example rig_preview                  # live, animated
//! cargo run --example rig_preview -- --shot FILE   # save a PNG and exit
//!   --skin a..r   which character (default c)
//!   --at T        animation clock for the shot, seconds (default 0.6)
//!   --only N      frame just the Nth pose (0-based), close up
//! ```
//! With no `--shot` it animates (walk, crawl and jump cycle) until Escape.

use std::f32::consts::FRAC_PI_2;

use macroquad::miniquad::{Comparison, PipelineParams, ShaderSource, TextureWrap};
use macroquad::models::{draw_mesh, Mesh};
use macroquad::prelude::*;

use mfps::client::render::optics;
use mfps::client::render::viewmodel::layout;
use mfps::game::trace::{BODY_RADIUS, HEAD_RADIUS};
use mfps::game::{Stance, Weapon, PLAYER_HEIGHT};
use mfps::mesh3d::Model;
use mfps::obj;
use mfps::rig::{AnimState, HumanoidRig};

/// Same as the renderer's: the Kenney guns and characters share a scale.
const HELD_GUN: f32 = 0.27;
const SPACING: f32 = 1.05;

fn arg_value(name: &str) -> Option<String> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == name)
        .and_then(|i| args.get(i + 1).cloned())
}

fn main() {
    let conf = Conf {
        window_title: "rig_preview".to_string(),
        window_width: 1600,
        window_height: 900,
        window_resizable: false,
        ..Default::default()
    };
    macroquad::Window::from_config(conf, run());
}

const VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
attribute vec4 normal;
varying lowp vec4 color;
varying mediump vec2 uv;
varying mediump vec3 nrm;
uniform mat4 Model;
uniform mat4 Projection;
void main() {
    nrm = normal.xyz;
    color = color0 / 255.0;
    uv = texcoord;
    gl_Position = Projection * Model * vec4(position, 1.0);
}
"#;

/// Texture times vertex colour, with a key light from above-front so the
/// blocks read as solids.
const FRAGMENT: &str = r#"#version 100
precision mediump float;
varying lowp vec4 color;
varying mediump vec2 uv;
varying mediump vec3 nrm;
uniform sampler2D Texture;
void main() {
    vec3 n = normalize(nrm + vec3(0.0, 0.0001, 0.0));
    float key = max(dot(n, normalize(vec3(0.4, 0.8, 0.5))), 0.0);
    vec4 base = texture2D(Texture, uv) * color;
    gl_FragColor = vec4(base.rgb * (0.45 + 0.65 * key), base.a);
}
"#;

/// Depth-tested, depth-writing: macroquad's default pipeline is neither.
fn solid_material() -> Material {
    load_material(
        ShaderSource::Glsl {
            vertex: VERTEX,
            fragment: FRAGMENT,
        },
        MaterialParams {
            pipeline_params: PipelineParams {
                depth_test: Comparison::LessOrEqual,
                depth_write: true,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .expect("preview shader compiles")
}

/// One character in the row: a label, its stance for the hitbox, and how
/// its animation state moves with the clock.
struct Pose {
    label: &'static str,
    stance: Stance,
    state: fn(f32) -> AnimState,
}

fn poses() -> Vec<Pose> {
    vec![
        Pose {
            label: "stand",
            stance: Stance::Stand,
            state: |t| AnimState {
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "walk",
            stance: Stance::Stand,
            state: |t| AnimState {
                walk_phase: t * 7.0,
                speed: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "crouch",
            stance: Stance::Crouch,
            state: |t| AnimState {
                crouch: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "crouch walk",
            stance: Stance::Crouch,
            state: |t| AnimState {
                crouch: 1.0,
                walk_phase: t * 6.0,
                speed: Stance::Crouch.speed(),
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "prone",
            stance: Stance::Prone,
            state: |t| AnimState {
                prone: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "crawl",
            stance: Stance::Prone,
            state: |t| AnimState {
                prone: 1.0,
                walk_phase: t * 5.0,
                speed: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "jump",
            stance: Stance::Stand,
            state: |t| AnimState {
                // A 0.8 s hop, apex about 0.3 m.
                lift: (0.3 * (t * std::f32::consts::PI / 0.8).sin()).max(0.0),
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "sprint",
            stance: Stance::Stand,
            state: |t| AnimState {
                walk_phase: t * 9.0,
                speed: 1.0,
                sprint: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "slide",
            stance: Stance::Crouch,
            state: |t| AnimState {
                crouch: 1.0,
                slide: 1.0,
                speed: 1.0,
                walk_phase: t * 9.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "sprint>slide",
            stance: Stance::Crouch,
            state: |t| {
                // Sprinting, then into a slide and back up, every 2.4 s.
                let k = (t % 2.4) / 2.4;
                let slide = ((k - 0.3) / 0.12).clamp(0.0, 1.0) * ((0.85 - k) / 0.12).clamp(0.0, 1.0);
                let sprint = 1.0 - ((k - 0.3) / 0.12).clamp(0.0, 1.0) * ((1.0 - k) / 0.1).clamp(0.0, 1.0);
                AnimState {
                    walk_phase: t * 9.0,
                    speed: 1.0,
                    sprint,
                    slide,
                    crouch: slide,
                    time: t,
                    ..AnimState::default()
                }
            },
        },
        Pose {
            label: "sprint ADS",
            stance: Stance::Stand,
            state: |t| AnimState {
                walk_phase: t * 9.0,
                speed: 1.0,
                sprint: 1.0,
                aim: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "stand ADS",
            stance: Stance::Stand,
            state: |t| AnimState {
                aim: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "crouch ADS",
            stance: Stance::Crouch,
            state: |t| AnimState {
                crouch: 1.0,
                aim: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "prone ADS",
            stance: Stance::Prone,
            state: |t| AnimState {
                prone: 1.0,
                aim: 1.0,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "aim in/out",
            stance: Stance::Stand,
            state: |t| AnimState {
                // Up and down once every two seconds, dwelling at each end.
                aim: ((t * std::f32::consts::PI).sin() * 1.6).clamp(-0.5, 0.5) + 0.5,
                aim_pitch: 0.2,
                time: t,
                ..AnimState::default()
            },
        },
        Pose {
            label: "dead (prone)",
            stance: Stance::Prone,
            state: |t| AnimState {
                prone: 1.0,
                death: (t * 1.5 % 2.0).min(1.0),
                time: t,
                ..AnimState::default()
            },
        },
    ]
}

/// The first `map_Kd` file an MTL names.
fn map_kd(mtl: &str) -> Option<String> {
    mtl.lines().find_map(|line| {
        line.trim()
            .strip_prefix("map_Kd")
            .map(|rest| rest.trim().to_string())
    })
}

async fn texture(path: &str) -> Texture2D {
    let texture = load_texture(path).await.expect("texture loads");
    texture.set_filter(FilterMode::Nearest);
    // Kenney's UVs run outside 0..1, as the game's library allows for.
    let id = texture.raw_miniquad_id();
    // Safe: called from the async main with a live graphics context.
    let gl = unsafe { get_internal_gl() };
    gl.quad_context
        .texture_set_wrap(id, TextureWrap::Repeat, TextureWrap::Repeat);
    texture
}

fn empty_mesh(texture: &Texture2D) -> Mesh {
    Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texture: Some(texture.clone()),
    }
}

/// Model-to-world for a character at `x` along the row, turned to face -X
/// so the side camera sees it in profile.
fn placed(index: usize) -> Mat4 {
    Mat4::from_translation(vec3(index as f32 * SPACING, 0.0, 0.0))
        * Mat4::from_rotation_y(FRAC_PI_2)
}

/// Draw one stance's hitbox: the body cylinder and the head sphere, raised
/// by the jump lift like the server's test is.
fn draw_hitbox(at: Vec3, stance: Stance, lift: f32) {
    let radius = if stance == Stance::Prone {
        BODY_RADIUS * 1.2
    } else {
        BODY_RADIUS
    };
    let body = Color::new(0.2, 0.9, 1.0, 0.9);
    let head = Color::new(1.0, 0.35, 0.3, 0.95);
    let top = stance.body_top();
    let segments = 32;
    for k in 0..segments {
        let a0 = k as f32 / segments as f32 * std::f32::consts::TAU;
        let a1 = (k + 1) as f32 / segments as f32 * std::f32::consts::TAU;
        let p0 = at + vec3(a0.cos() * radius, lift, a0.sin() * radius);
        let p1 = at + vec3(a1.cos() * radius, lift, a1.sin() * radius);
        draw_line_3d(p0, p1, body);
        draw_line_3d(p0 + Vec3::Y * top, p1 + Vec3::Y * top, body);
        if k % 8 == 0 {
            draw_line_3d(p0, p0 + Vec3::Y * top, body);
        }
    }
    let centre = at + Vec3::Y * (stance.head_center() + lift);
    draw_sphere_wires(centre, HEAD_RADIUS, None, head);
}

/// The floor, then the posed characters (depth-tested, with `material`),
/// then the hitboxes as wires on top of everything.
fn draw_scene(
    rig: &HumanoidRig,
    skin: &Texture2D,
    gun: (&Model, &Texture2D, &Model),
    material: &Material,
    t: f32,
    hitboxes: bool,
) {
    let length = SPACING * poses().len() as f32;
    draw_plane(
        vec3(length * 0.5 - SPACING * 0.5, 0.0, 0.0),
        vec2(length * 0.5 + 0.3, 1.2),
        None,
        Color::new(0.33, 0.35, 0.4, 1.0),
    );
    let mut x = -0.6;
    while x < length {
        draw_line_3d(
            vec3(x, 0.0, -1.2),
            vec3(x, 0.0, 1.2),
            Color::new(0.42, 0.44, 0.5, 1.0),
        );
        x += 0.25;
    }

    let l = layout(Weapon::Smg);
    let grip = vec3(0.0, l.min.y * 0.55, l.max.z * 0.35);
    gl_use_material(material);
    for (i, pose) in poses().iter().enumerate() {
        let state = (pose.state)(t);
        let world = placed(i);
        let mut body = empty_mesh(skin);
        rig.append_posed(&mut body, world, &state, WHITE);
        draw_mesh(&body);
        let mut held = empty_mesh(gun.1);
        let frame = world
            * rig.right_hand(&state)
            * Mat4::from_scale(Vec3::splat(HELD_GUN))
            * Mat4::from_translation(-grip);
        gun.0.append_to(&mut held, frame, WHITE);
        draw_mesh(&held);
        // Its red dot, on the rail where the game mounts it.
        let mut sight = Mesh {
            vertices: Vec::new(),
            indices: Vec::new(),
            texture: None,
        };
        gun.2.append_to(
            &mut sight,
            frame * optics::mount(Weapon::Smg).matrix(),
            WHITE,
        );
        draw_mesh(&sight);
    }
    gl_use_default_material();

    if hitboxes {
        for (i, pose) in poses().iter().enumerate() {
            let state = (pose.state)(t);
            draw_hitbox(
                placed(i).transform_point3(Vec3::ZERO),
                pose.stance,
                state.lift,
            );
        }
    }
}

async fn run() {
    let skin_letter = arg_value("--skin").unwrap_or_else(|| "c".to_string());
    let shot = arg_value("--shot");
    let only: Option<usize> = arg_value("--only").and_then(|s| s.parse().ok());
    let at: f32 = arg_value("--at")
        .and_then(|s| s.parse().ok())
        .unwrap_or(0.6);

    let dir = "assets/models/characters";
    let obj_text = std::fs::read_to_string(format!("{dir}/character-{skin_letter}.obj"))
        .expect("character obj");
    let mtl_text = std::fs::read_to_string(format!("{dir}/character-{skin_letter}.mtl")).ok();
    let groups = obj::load_groups(&obj_text, mtl_text.as_deref()).expect("character parses");
    let rig = HumanoidRig::from_groups(groups, PLAYER_HEIGHT, true).expect("character rigs");
    let skin_file = mtl_text
        .as_deref()
        .and_then(map_kd)
        .unwrap_or_else(|| format!("texture-{skin_letter}.png"));
    let skin = texture(&format!("{dir}/{skin_file}")).await;

    let gun_text = std::fs::read_to_string("assets/models/weapons/smg.obj").expect("gun obj");
    let gun_mtl = std::fs::read_to_string("assets/models/weapons/smg.mtl").ok();
    let gun_model = obj::load(&gun_text, gun_mtl.as_deref())
        .expect("gun parses")
        .model;
    let gun_tex = texture("assets/models/weapons/colormap.png").await;
    // The SMG's red dot (the body only: the glass needs the game's blending).
    let sight = std::fs::read_to_string("assets/models/optics/red-dot.obj")
        .ok()
        .and_then(|text| {
            let mtl = std::fs::read_to_string("assets/models/optics/red-dot.mtl").ok();
            obj::load_groups(&text, mtl.as_deref()).ok()
        })
        .and_then(|groups| optics::from_groups(optics::Optic::RedDot, groups, Vec2::ZERO))
        .unwrap_or_else(|| optics::build(optics::Optic::RedDot, Vec2::ZERO))
        .body;

    let material = solid_material();
    let started = get_time();
    let mut frames = 0;
    loop {
        if is_key_pressed(KeyCode::Escape) {
            return;
        }
        let t = if shot.is_some() {
            at
        } else {
            (get_time() - started) as f32
        };
        clear_background(Color::new(0.1, 0.11, 0.14, 1.0));
        let (w, h) = (screen_width() as i32, screen_height() as i32);
        let middle = only.map_or(SPACING * (poses().len() as f32 - 1.0) * 0.5, |i| {
            i as f32 * SPACING
        });
        // How far the cameras stand back: the whole row, or one character.
        // (The whole row was framed for eight; it has grown since.)
        let back = if only.is_some() {
            0.45
        } else {
            (poses().len() as f32 / 8.0).max(1.0)
        };

        // Top: side view, long lens so heights compare across the row.
        let half = (w as f32) / (h as f32 * 0.5);
        let side = Camera3D {
            position: vec3(middle, 0.5, 12.6 * back),
            target: vec3(middle, 0.5, 0.0),
            up: Vec3::Y,
            fovy: 0.2,
            aspect: Some(half),
            viewport: Some((0, h / 2, w, h / 2)),
            ..Default::default()
        };
        set_camera(&side);
        draw_scene(
            &rig,
            &skin,
            (&gun_model, &gun_tex, &sight),
            &material,
            t,
            true,
        );

        // Bottom: three-quarter view from in front and to the side.
        set_camera(&Camera3D {
            position: vec3(middle, 0.1, 0.0) + vec3(-2.6, 1.7, 5.0) * back,
            target: vec3(middle, 0.1, 0.0),
            up: Vec3::Y,
            fovy: 0.55,
            aspect: Some(half),
            viewport: Some((0, 0, w, h / 2)),
            ..Default::default()
        });
        draw_scene(
            &rig,
            &skin,
            (&gun_model, &gun_tex, &sight),
            &material,
            t,
            false,
        );

        set_default_camera();
        // Labels over each character in the side view.
        let to_screen = side.matrix();
        for (i, pose) in poses().iter().enumerate() {
            let ndc = to_screen.project_point3(placed(i).transform_point3(vec3(0.0, 1.22, 0.0)));
            let x = (ndc.x + 1.0) * 0.5 * w as f32;
            let y = (1.0 - ndc.y) * 0.5 * h as f32 * 0.5;
            let size = measure_text(pose.label, None, 20, 1.0);
            draw_text(pose.label, x - size.width * 0.5, y, 20.0, WHITE);
        }
        draw_text(
            "side view: cyan = body cylinder, red = head sphere (game::trace hitboxes)",
            12.0,
            h as f32 * 0.5 - 10.0,
            18.0,
            Color::new(1.0, 1.0, 1.0, 0.6),
        );
        draw_line(0.0, h as f32 * 0.5, w as f32, h as f32 * 0.5, 1.0, DARKGRAY);

        frames += 1;
        if let Some(path) = &shot {
            // A couple of frames first, so the textures are up.
            if frames >= 3 {
                if let Some(parent) = std::path::Path::new(path).parent() {
                    let _ = std::fs::create_dir_all(parent);
                }
                get_screen_data().export_png(path);
                println!("saved {path}");
                return;
            }
        }
        next_frame().await;
    }
}
