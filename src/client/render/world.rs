//! The static level: maze surfaces, props, neon trims, and the classic
//! 1974 wireframe. Built once per map; only the classic lines are re-faced
//! to the camera each frame.

use std::f32::consts::FRAC_PI_2;

use macroquad::models::{draw_mesh, Mesh};
use macroquad::prelude::*;

use super::batch::{rgba, ribbon, Batch};
use super::library::{Library, Sprite, TexId};
use crate::game::{Map, Theme, WALL_HEIGHT};
use crate::maze::Maze;
use crate::mesh3d;

/// Per-theme mood: what the void is, how thick the air is.
#[derive(Clone, Copy, Debug)]
pub struct Palette {
    pub clear: Color,
    pub fog: Vec3,
    pub fog_start: f32,
    pub fog_end: f32,
    pub fog_max: f32,
    pub ambient: f32,
    pub headlamp: Vec3,
    pub headlamp_radius: f32,
}

pub fn palette(theme: Theme, classic: bool) -> Palette {
    if classic {
        return Palette {
            clear: BLACK,
            fog: Vec3::ZERO,
            fog_start: 5.0,
            fog_end: 26.0,
            fog_max: 0.8,
            ambient: 1.0,
            headlamp: Vec3::ZERO,
            headlamp_radius: 1.0,
        };
    }
    let (fog, fog_start, fog_end, ambient, headlamp) = match theme {
        // Cold, clinical, long sight lines.
        Theme::Facility => (
            vec3(0.045, 0.055, 0.075),
            2.5,
            15.0,
            0.62,
            vec3(0.45, 0.47, 0.5),
        ),
        // Close, warm and dark: the torches do the work.
        Theme::Dungeon => (
            vec3(0.03, 0.02, 0.015),
            1.5,
            10.0,
            0.42,
            vec3(0.5, 0.4, 0.28),
        ),
        // Deep violet haze that the glowing trims cut through.
        Theme::Neon => (
            vec3(0.025, 0.01, 0.05),
            3.0,
            17.0,
            0.55,
            vec3(0.35, 0.3, 0.45),
        ),
        Theme::Classic => (
            vec3(0.02, 0.02, 0.03),
            3.0,
            16.0,
            0.62,
            vec3(0.45, 0.45, 0.45),
        ),
    };
    Palette {
        clear: Color::new(fog.x, fog.y, fog.z, 1.0),
        fog,
        fog_start,
        fog_end,
        fog_max: 1.0,
        ambient,
        headlamp,
        headlamp_radius: 4.5,
    }
}

/// A light a prop gives off (torches, lanterns), flickered each frame.
#[derive(Clone, Copy, Debug)]
pub struct PropLight {
    pub pos: Vec3,
    pub color: Vec3,
    pub radius: f32,
    /// Where on its glow sprite it burns, and how big.
    pub flame: Vec3,
    pub flame_size: f32,
    pub seed: f32,
}

pub struct World {
    pub walls: Mesh,
    pub floor: Mesh,
    pub ceiling: Mesh,
    /// Classic mode's occluders: the walls again, in black.
    pub black_walls: Mesh,
    /// One batch per prop texture.
    pub props: Vec<Batch>,
    /// Neon theme's emissive edge strips (glow material).
    pub trims: Option<Batch>,
    pub prop_lights: Vec<PropLight>,
    /// The 1974 view: every visible edge of the maze, merged into long runs.
    pub edges: Vec<(Vec3, Vec3)>,
}

impl World {
    pub fn build(map: &Map, lib: &Library) -> World {
        let maze = &map.maze;
        let mut walls = mesh3d::wall_mesh(maze);
        let mut floor = mesh3d::floor_mesh(maze);
        let mut ceiling = mesh3d::ceiling_mesh(maze);
        walls.texture = lib.texture_of(lib.wall);
        floor.texture = lib.texture_of(lib.floor);
        ceiling.texture = lib.texture_of(lib.ceiling);

        let mut black_walls = mesh3d::wall_mesh(maze);
        for v in &mut black_walls.vertices {
            v.color = [0, 0, 0, 255];
        }

        let mut props: Vec<(TexId, Batch)> = Vec::new();
        let mut prop_lights = Vec::new();
        for (i, prop) in map.props.iter().enumerate() {
            let Some(mdl) = lib.props.get(&prop.kind) else {
                continue;
            };
            let slot = match props.iter().position(|(tex, _)| *tex == mdl.tex) {
                Some(slot) => slot,
                None => {
                    props.push((mdl.tex, Batch::new(lib.texture_of(mdl.tex))));
                    props.len() - 1
                }
            };
            // Same heading convention as players; the terminal's screen is
            // on its +Z side, so it turns the other way round.
            let turn = if prop.kind == "terminal" {
                FRAC_PI_2
            } else {
                -FRAC_PI_2
            };
            let world = Mat4::from_translation(vec3(prop.x, 0.0, prop.y))
                * Mat4::from_rotation_y(-prop.yaw + turn);
            let mesh = props[slot]
                .1
                .room(mdl.model.vertices.len(), mdl.model.indices.len());
            mdl.model.append_to(mesh, world, WHITE);

            let seed = i as f32 * 1.37;
            match prop.kind.as_str() {
                "brazier" => prop_lights.push(PropLight {
                    pos: vec3(prop.x, 0.45, prop.y),
                    color: vec3(1.9, 0.95, 0.35),
                    radius: 3.6,
                    flame: vec3(prop.x, 0.2, prop.y),
                    flame_size: 0.2,
                    seed,
                }),
                "lantern" => prop_lights.push(PropLight {
                    pos: vec3(prop.x, 0.3, prop.y),
                    color: vec3(1.2, 0.8, 0.35),
                    radius: 2.2,
                    flame: vec3(prop.x, 0.19, prop.y),
                    flame_size: 0.07,
                    seed,
                }),
                "beacon" => prop_lights.push(PropLight {
                    pos: vec3(prop.x, 0.55, prop.y),
                    color: vec3(1.4, 0.55, 0.15),
                    radius: 1.8,
                    flame: vec3(prop.x, 0.5, prop.y),
                    flame_size: 0.1,
                    seed,
                }),
                _ => {}
            }
        }

        let trims = (map.theme == Theme::Neon).then(|| trim_mesh(maze, lib.texture_of(lib.atlas)));

        World {
            walls,
            floor,
            ceiling,
            black_walls,
            props: props.into_iter().map(|(_, batch)| batch).collect(),
            trims,
            prop_lights,
            edges: classic_edges(maze),
        }
    }

    /// The textured level, with the lit material already in use.
    pub fn draw_solid(&self) {
        draw_mesh(&self.floor);
        draw_mesh(&self.ceiling);
        draw_mesh(&self.walls);
        for batch in &self.props {
            batch.draw();
        }
    }
}

/// One wall face as its bottom edge (a to b, seen from the open side, a on
/// the left) and outward normal.
struct Face {
    a: Vec3,
    b: Vec3,
    normal: Vec3,
}

fn wall_faces(maze: &Maze) -> Vec<Face> {
    let mut faces = Vec::new();
    for cy in 0..maze.height as i32 {
        for cx in 0..maze.width as i32 {
            if !maze.is_wall(cx, cy) {
                continue;
            }
            let (x0, z0, x1, z1) = (cx as f32, cy as f32, cx as f32 + 1.0, cy as f32 + 1.0);
            if !maze.is_wall(cx + 1, cy) {
                faces.push(Face {
                    a: vec3(x1, 0.0, z1),
                    b: vec3(x1, 0.0, z0),
                    normal: Vec3::X,
                });
            }
            if !maze.is_wall(cx - 1, cy) {
                faces.push(Face {
                    a: vec3(x0, 0.0, z0),
                    b: vec3(x0, 0.0, z1),
                    normal: Vec3::NEG_X,
                });
            }
            if !maze.is_wall(cx, cy + 1) {
                faces.push(Face {
                    a: vec3(x0, 0.0, z1),
                    b: vec3(x1, 0.0, z1),
                    normal: Vec3::Z,
                });
            }
            if !maze.is_wall(cx, cy - 1) {
                faces.push(Face {
                    a: vec3(x1, 0.0, z0),
                    b: vec3(x0, 0.0, z0),
                    normal: Vec3::NEG_Z,
                });
            }
        }
    }
    faces
}

/// Glowing strips along the foot and the top of every wall: a hot thin core
/// and a soft halo bleeding up (or down) the wall.
/// Built as a chunked batch: five quads a face would overflow one u16 mesh
/// on the largest editor maps.
fn trim_mesh(maze: &Maze, texture: Option<Texture2D>) -> Batch {
    let mut batch = Batch::new(texture);
    let uv = Sprite::Solid.uv();
    let foot = [0.15, 0.95, 1.0];
    let crown = [1.0, 0.2, 0.85];
    let normal = Vec4::ZERO;
    for face in wall_faces(maze) {
        let mesh = batch.room(20, 30);
        let off = face.normal * 0.004;
        let (a, b) = (face.a + off, face.b + off);
        let up = |p: Vec3, h: f32| p + Vec3::Y * h;
        let band = |mesh: &mut Mesh, y0: f32, y1: f32, c0: [f32; 4], c1: [f32; 4]| {
            let base = mesh.vertices.len() as u16;
            for (p, c) in [
                (up(a, y1), c1),
                (up(a, y0), c0),
                (up(b, y0), c0),
                (up(b, y1), c1),
            ] {
                mesh.vertices.push(macroquad::models::Vertex {
                    position: p,
                    uv: vec2(uv.u0, uv.v0),
                    color: rgba(c),
                    normal,
                });
            }
            mesh.indices
                .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
        };
        let rgba_of = |c: [f32; 3], a: f32| [c[0], c[1], c[2], a];
        band(mesh, 0.0, 0.03, rgba_of(foot, 1.0), rgba_of(foot, 1.0));
        band(mesh, 0.03, 0.22, rgba_of(foot, 0.35), rgba_of(foot, 0.0));
        let top = WALL_HEIGHT;
        band(
            mesh,
            top - 0.025,
            top,
            rgba_of(crown, 1.0),
            rgba_of(crown, 1.0),
        );
        band(
            mesh,
            top - 0.16,
            top - 0.025,
            rgba_of(crown, 0.0),
            rgba_of(crown, 0.3),
        );
        // And a matching glow on the floor in front of the foot strip.
        let fa = face.a + face.normal * 0.004 + Vec3::Y * 0.002;
        let fb = face.b + face.normal * 0.004 + Vec3::Y * 0.002;
        let out = face.normal * 0.18;
        let base = mesh.vertices.len() as u16;
        for (p, alpha) in [(fa + out, 0.0), (fa, 0.3), (fb, 0.3), (fb + out, 0.0)] {
            mesh.vertices.push(macroquad::models::Vertex {
                position: p,
                uv: vec2(uv.u0, uv.v0),
                color: rgba(rgba_of(foot, alpha)),
                normal,
            });
        }
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
    batch
}

/// Every edge the 1974 view outlines: the top and bottom of each wall run,
/// merged along straight walls, and a vertical line at every corner (where
/// the wall turns, never in the middle of a flat wall).
pub fn classic_edges(maze: &Maze) -> Vec<(Vec3, Vec3)> {
    let (w, h) = (maze.width as i32, maze.height as i32);
    let wall = |x: i32, y: i32| maze.is_wall(x, y);
    let mut edges = Vec::new();
    let mut push_run = |from: Vec3, to: Vec3| {
        edges.push((from, to));
        edges.push((from + Vec3::Y * WALL_HEIGHT, to + Vec3::Y * WALL_HEIGHT));
    };

    // Lines of constant z (running along x).
    for j in 0..=h {
        let mut start = None;
        for i in 0..=w {
            let face = i < w && wall(i, j - 1) != wall(i, j);
            match (face, start) {
                (true, None) => start = Some(i),
                (false, Some(s)) => {
                    push_run(vec3(s as f32, 0.0, j as f32), vec3(i as f32, 0.0, j as f32));
                    start = None;
                }
                _ => {}
            }
        }
    }
    // Lines of constant x (running along z).
    for i in 0..=w {
        let mut start = None;
        for j in 0..=h {
            let face = j < h && wall(i - 1, j) != wall(i, j);
            match (face, start) {
                (true, None) => start = Some(j),
                (false, Some(s)) => {
                    push_run(vec3(i as f32, 0.0, s as f32), vec3(i as f32, 0.0, j as f32));
                    start = None;
                }
                _ => {}
            }
        }
    }
    // Corners.
    for j in 0..=h {
        for i in 0..=w {
            let west = wall(i - 1, j - 1) != wall(i - 1, j);
            let east = wall(i, j - 1) != wall(i, j);
            let north = wall(i - 1, j - 1) != wall(i, j - 1);
            let south = wall(i - 1, j) != wall(i, j);
            if (west || east) && (north || south) {
                let foot = vec3(i as f32, 0.0, j as f32);
                edges.push((foot, foot + Vec3::Y * WALL_HEIGHT));
            }
        }
    }
    edges
}

/// Screen-constant line width: `pixels` wide at any distance.
pub fn line_width(pixels: f32, distance: f32, fovy: f32, screen_h: f32) -> f32 {
    pixels * 2.0 * (fovy * 0.5).tan() * distance / screen_h.max(1.0)
}

/// Stamp the classic edges as glowing vector lines into `glow`.
#[allow(clippy::too_many_arguments)]
pub fn classic_lines(
    edges: &[(Vec3, Vec3)],
    glow: &mut Batch,
    eye: Vec3,
    forward: Vec3,
    fovy: f32,
    screen_h: f32,
    color: [f32; 3],
    reach: f32,
) {
    let beam = Sprite::Beam.uv();
    let core = rgba([color[0], color[1], color[2], 1.0]);
    let halo = rgba([color[0], color[1], color[2], 0.22]);
    for &(a, b) in edges {
        let (da, db) = ((a - eye).dot(forward), (b - eye).dot(forward));
        if da < 0.0 && db < 0.0 {
            continue;
        }
        let (la, lb) = ((a - eye).length(), (b - eye).length());
        if la > reach && lb > reach {
            continue;
        }
        // Pulled a hair toward the eye so the black walls behind never win
        // the depth test against their own outline.
        let (pa, pb) = (a + (eye - a) * 0.006, b + (eye - b) * 0.006);
        let (wa, wb) = (
            line_width(2.2, la, fovy, screen_h),
            line_width(2.2, lb, fovy, screen_h),
        );
        let mesh = glow.room(8, 12);
        ribbon(mesh, pa, pb, eye, (wa, wb), beam, core, core);
        ribbon(mesh, pa, pb, eye, (wa * 5.0, wb * 5.0), beam, halo, halo);
    }
}

/// A unit wire sphere (eyeball) as line segments: meridians, parallels, and
/// the iris and pupil rings facing local -Z.
pub fn wire_eye() -> Vec<(Vec3, Vec3)> {
    let mut lines = Vec::new();
    let steps = 20;
    let circle = |lines: &mut Vec<(Vec3, Vec3)>, f: &dyn Fn(f32) -> Vec3| {
        for s in 0..steps {
            let a = s as f32 / steps as f32 * std::f32::consts::TAU;
            let b = (s + 1) as f32 / steps as f32 * std::f32::consts::TAU;
            lines.push((f(a), f(b)));
        }
    };
    for m in 0..4 {
        let turn = m as f32 * std::f32::consts::PI / 4.0;
        circle(&mut lines, &|a| {
            let p = vec3(a.cos(), a.sin(), 0.0);
            vec3(p.x * turn.cos(), p.y, p.x * turn.sin())
        });
    }
    for y in [-0.5f32, 0.5] {
        let r = (1.0 - y * y).sqrt();
        circle(&mut lines, &|a| vec3(a.cos() * r, y, a.sin() * r));
    }
    for (z, r) in [(-0.9f32, 0.436f32), (-0.97, 0.22)] {
        circle(&mut lines, &|a| vec3(a.cos() * r, a.sin() * r, z));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_single_room_outlines_as_a_box() {
        let mut maze = Maze::solid(3, 3);
        maze.set_wall(1, 1, false);
        // Four floor edges, four ceiling edges, four corner uprights.
        assert_eq!(classic_edges(&maze).len(), 12);
    }

    #[test]
    fn a_straight_corridor_merges_into_long_runs() {
        let mut maze = Maze::solid(7, 3);
        for x in 1..=5 {
            maze.set_wall(x, 1, false);
        }
        let edges = classic_edges(&maze);
        assert_eq!(edges.len(), 12, "a corridor is still a long box");
        let longest = edges
            .iter()
            .map(|(a, b)| (*b - *a).length())
            .fold(0.0, f32::max);
        assert!((longest - 5.0).abs() < 1e-5);
    }

    #[test]
    fn an_l_bend_has_an_inner_and_outer_corner() {
        // .#   open (1,1), (2,1), (1,2)
        let mut maze = Maze::solid(4, 4);
        maze.set_wall(1, 1, false);
        maze.set_wall(2, 1, false);
        maze.set_wall(1, 2, false);
        let edges = classic_edges(&maze);
        let uprights = edges
            .iter()
            .filter(|(a, b)| (a.x, a.z) == (b.x, b.z))
            .count();
        // Five convex corners and the one concave corner at (2, 2).
        assert_eq!(uprights, 6);
        assert!(edges
            .iter()
            .any(|(a, b)| a.x == 2.0 && a.z == 2.0 && b.y == WALL_HEIGHT));
    }

    #[test]
    fn line_width_is_constant_on_screen() {
        let near = line_width(2.0, 1.0, 1.0, 768.0);
        let far = line_width(2.0, 10.0, 1.0, 768.0);
        assert!((far / near - 10.0).abs() < 1e-4);
    }

    #[test]
    fn neon_trims_stay_under_the_index_limit_on_the_largest_maps() {
        // A 41x41 checkerboard: the most wall faces an editor map can have.
        let mut maze = Maze::solid(41, 41);
        for y in 0..41 {
            for x in 0..41 {
                maze.set_wall(x, y, (x + y) % 2 == 0);
            }
        }
        let trims = trim_mesh(&maze, None);
        assert_eq!(trims.vertex_count(), wall_faces(&maze).len() * 20);
        assert!(trims.chunk_count() >= 2, "a map this busy should split");
        assert!(trims.largest_chunk() <= super::super::batch::CHUNK_VERTICES);
    }

    #[test]
    fn every_theme_has_a_mood() {
        for theme in crate::game::map::ALL_THEMES {
            let p = palette(theme, false);
            assert!(p.fog_end > p.fog_start && p.ambient > 0.2);
        }
        assert_eq!(palette(Theme::Neon, true).clear, BLACK);
    }
}
