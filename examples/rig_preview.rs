//! A look at the character rig's stances, with no game around it.
//!
//! Poses a row of Kenney characters - standing, crouched, crouch-walking,
//! prone, crawling, jumping and dead from prone - each holding a gun where
//! `HumanoidRig::right_hand` says, and draws the gameplay hitbox for each
//! stance over it (the body cylinder and the head sphere from
//! `game::trace`), so the pose can be checked against what a shot hits.
//! The top half is a side view (the hitboxes read as boxes and circles), the
//! bottom half a three-quarter view.
//!
//! ```text
//! cargo run --example rig_preview                  # live, animated
//! cargo run --example rig_preview -- --shot FILE   # save a PNG and exit
//!   --skin a..r   which character (default a)
//!   --at T        animation clock for the shot, seconds (default 0.6)
//! ```
//! With no `--shot` it animates (walk, crawl and jump cycle) until Escape.

use std::f32::consts::FRAC_PI_2;

use macroquad::models::{draw_mesh, Mesh};
use macroquad::prelude::*;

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
        window_width: 1400,
        window_height: 800,
        window_resizable: false,
        ..Default::default()
    };
    macroquad::Window::from_config(conf, run());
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
    Mat4::from_translation(vec3(index as f32 * SPACING, 0.0, 0.0)) * Mat4::from_rotation_y(FRAC_PI_2)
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

fn draw_scene(
    rig: &HumanoidRig,
    skin: &Texture2D,
    gun_model: &Model,
    gun_tex: &Texture2D,
    t: f32,
    hitboxes: bool,
) {
    let weapon = Weapon::Smg;
    let l = layout(weapon);
    let grip = vec3(0.0, l.min.y * 0.55, l.max.z * 0.35);
    for (i, pose) in poses().iter().enumerate() {
        let state = (pose.state)(t);
        let world = placed(i);
        // A macroquad mesh holds at most 65k vertices; one character each.
        let mut body = empty_mesh(skin);
        rig.append_posed(&mut body, world, &state, WHITE);
        draw_mesh(&body);
        let mut gun = empty_mesh(gun_tex);
        let frame = world
            * rig.right_hand(&state)
            * Mat4::from_scale(Vec3::splat(HELD_GUN))
            * Mat4::from_translation(-grip);
        gun_model.append_to(&mut gun, frame, WHITE);
        draw_mesh(&gun);
        if hitboxes {
            draw_hitbox(world.transform_point3(Vec3::ZERO), pose.stance, state.lift);
        }
    }
    // Floor, and the stance heights the poses are fitted to.
    let length = SPACING * poses().len() as f32;
    let floor = Color::new(0.35, 0.37, 0.42, 1.0);
    draw_plane(
        vec3(length * 0.5 - SPACING * 0.5, 0.0, 0.0),
        vec2(length * 0.5 + 0.3, 1.2),
        None,
        floor,
    );
    let mut x = -0.6;
    while x < length {
        draw_line_3d(vec3(x, 0.001, -1.2), vec3(x, 0.001, 1.2), Color::new(0.45, 0.47, 0.52, 1.0));
        x += 0.25;
    }
}

async fn run() {
    let skin_letter = arg_value("--skin").unwrap_or_else(|| "a".to_string());
    let shot = arg_value("--shot");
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
        let middle = SPACING * (poses().len() as f32 - 1.0) * 0.5;

        // Top: side view, long lens so heights compare across the row.
        set_camera(&Camera3D {
            position: vec3(middle, 0.35, 16.0),
            target: vec3(middle, 0.35, 0.0),
            up: Vec3::Y,
            fovy: 0.34,
            viewport: Some((0, h / 2, w, h / 2)),
            ..Default::default()
        });
        draw_scene(&rig, &skin, &gun_model, &gun_tex, t, true);

        // Bottom: three-quarter view from the front-left, no hitboxes.
        set_camera(&Camera3D {
            position: vec3(middle - 2.2, 2.2, 3.6),
            target: vec3(middle, 0.2, 0.0),
            up: Vec3::Y,
            fovy: 0.95,
            viewport: Some((0, 0, w, h / 2)),
            ..Default::default()
        });
        draw_scene(&rig, &skin, &gun_model, &gun_tex, t, false);

        set_default_camera();
        let n = poses().len();
        for (i, pose) in poses().iter().enumerate() {
            let x = (i as f32 + 0.5) / n as f32 * w as f32;
            let size = measure_text(pose.label, None, 22, 1.0);
            draw_text(pose.label, x - size.width * 0.5, 26.0, 22.0, WHITE);
        }
        draw_text(
            "cyan: body cylinder   red: head sphere   (side view, then 3/4 view)",
            12.0,
            h as f32 - 12.0,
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
