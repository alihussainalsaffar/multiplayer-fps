//! Geometry for the 3D renderer: maze meshes, an eyeball sphere and the gun.
//!
//! Everything here is pure maths on CPU-side vertex buffers, so it builds and
//! tests without a graphics context. Two macroquad limits shape the whole
//! module:
//!
//! * indices are `u16`, so a single mesh must stay under 65536 vertices;
//! * there is no texture wrap mode, so tiled UVs across a big quad do *not*
//!   repeat. Every face therefore gets its own quad with UV 0..1, which is
//!   why the maze is emitted cell by cell instead of as two huge planes.
//!
//! There is also no per-mesh transform in macroquad, so anything that moves
//! (a player's eyeball, the held gun) is kept as a [`Model`] in local space
//! and stamped into a mesh with the transform baked in, once per frame.

use macroquad::models::{Mesh, Vertex};
use macroquad::prelude::*;

use crate::maze::Maze;

/// Walls are exactly one cell tall, so the world is a cube grid.
/// The game's wall height: one source of truth for geometry and rules.
pub const WALL_HEIGHT: f32 = crate::game::WALL_HEIGHT;
/// The camera sits halfway up the wall; so does the centre of an eyeball.
pub const EYE_HEIGHT: f32 = 0.5;

// Flat shading baked into the vertex colours. A maze lit by nothing at all
// reads as one grey mass because every face has the same brightness, so each
// orientation gets its own tone and the corners become legible again.
const SHADE_POS_X: f32 = 1.0;
const SHADE_NEG_X: f32 = 0.82;
const SHADE_POS_Z: f32 = 0.92;
const SHADE_NEG_Z: f32 = 0.72;
/// Extra darkening at the foot of a wall: cheap fake ambient occlusion where
/// the wall meets the floor.
const FOOT_SHADE: f32 = 0.62;
const FLOOR_SHADE: f32 = 0.70;
// Bright enough to actually see. The ceiling texture is already the darkest
// of the three, so leaving the lighting dark on top of it rendered it black.
const CEILING_SHADE: f32 = 0.78;

/// How dark an unlit face of an untextured model gets. The gun is shaded by
/// this fake light only, so it must never reach pure black.
// The weapon fills a corner of the screen with no light near it, so it needs
// a generous ambient term or it reads as a black cut-out.
const AMBIENT: f32 = 0.62;

/// UVs of a quad pushed corner by corner, starting top-left and running
/// counter-clockwise as seen from the front face.
const QUAD_UV: [(f32, f32); 4] = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)];

/// Geometry in local space, ready to be stamped into a mesh with a transform.
pub struct Model {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u16>,
}

impl Model {
    pub fn new() -> Model {
        Model {
            vertices: Vec::new(),
            indices: Vec::new(),
        }
    }

    /// Append this model into `mesh`, transformed and tinted. Indices are
    /// rebased onto the vertices already in `mesh`.
    ///
    /// Called every frame for every visible player, so it extends the target
    /// buffers in place and never builds an intermediate `Vec`.
    pub fn append_to(&self, mesh: &mut Mesh, transform: Mat4, tint: Color) {
        let base = mesh.vertices.len() as u16;
        mesh.vertices.reserve(self.vertices.len());
        for vertex in &self.vertices {
            let position = transform.transform_point3(vertex.position);
            // Normals turn with the model, or a lighting shader would light a
            // rotated instance as if it still faced its file's way. `w` is
            // free user data (the renderer's emissive flag) and passes through.
            let normal = transform
                .transform_vector3(vertex.normal.truncate())
                .extend(vertex.normal.w);
            let [r, g, b, a] = vertex.color;
            mesh.vertices.push(Vertex {
                position,
                uv: vertex.uv,
                color: [
                    scale_channel(r, tint.r),
                    scale_channel(g, tint.g),
                    scale_channel(b, tint.b),
                    scale_channel(a, tint.a),
                ],
                normal,
            });
        }
        mesh.indices.reserve(self.indices.len());
        mesh.indices
            .extend(self.indices.iter().map(|index| index + base));
    }

    pub fn vertex_count(&self) -> usize {
        self.vertices.len()
    }

    /// Axis-aligned bounds of the vertices, `(ZERO, ZERO)` when empty.
    pub fn bounds(&self) -> (Vec3, Vec3) {
        if self.vertices.is_empty() {
            return (Vec3::ZERO, Vec3::ZERO);
        }
        self.vertices.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), v| (lo.min(v.position), hi.max(v.position)),
        )
    }

    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    /// Push one quad. `corners` starts at the top-left as seen from the front
    /// and runs counter-clockwise from there, which is the winding macroquad's
    /// front faces use.
    fn push_quad(&mut self, corners: [Vec3; 4], colors: [Color; 4]) {
        let base = self.vertices.len() as u16;
        for ((corner, color), (u, v)) in corners.iter().zip(colors).zip(QUAD_UV) {
            self.vertices
                .push(Vertex::new(corner.x, corner.y, corner.z, u, v, color));
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

impl Default for Model {
    fn default() -> Model {
        Model::new()
    }
}

/// Multiply one 0..255 colour channel by a 0..1 tint factor.
fn scale_channel(channel: u8, factor: f32) -> u8 {
    (channel as f32 * factor).clamp(0.0, 255.0) as u8
}

fn grey(level: f32) -> Color {
    Color::new(level, level, level, 1.0)
}

fn dim(color: Color, level: f32) -> Color {
    Color::new(color.r * level, color.g * level, color.b * level, color.a)
}

/// Fake directional light for the untextured models. `ambient` is the
/// brightness of a face turned away from it; the emissive accent on the gun
/// passes a high value so it stays bright from every angle.
fn lit(color: Color, normal: Vec3, ambient: f32) -> Color {
    let light = vec3(0.35, 0.86, 0.37).normalize();
    let lambert = normal.normalize_or_zero().dot(light).max(0.0);
    dim(color, ambient + (1.0 - ambient) * lambert)
}

/// An empty mesh with room reserved for `faces` quads.
fn mesh_with_capacity(faces: usize) -> Mesh {
    Mesh {
        vertices: Vec::with_capacity(faces * 4),
        indices: Vec::with_capacity(faces * 6),
        texture: None,
    }
}

/// Push a quad straight into a mesh. Same winding and UVs as
/// [`Model::push_quad`]; the maze meshes have no transform to bake so they
/// skip the `Model` round trip entirely.
fn push_mesh_quad(mesh: &mut Mesh, corners: [Vec3; 4], colors: [Color; 4]) {
    // The face normal rides along for lighting shaders; the default
    // pipeline ignores it.
    let normal = (corners[1] - corners[0])
        .cross(corners[2] - corners[0])
        .normalize_or_zero()
        .extend(0.0);
    let base = mesh.vertices.len() as u16;
    for ((corner, color), (u, v)) in corners.iter().zip(colors).zip(QUAD_UV) {
        let mut vertex = Vertex::new(corner.x, corner.y, corner.z, u, v, color);
        vertex.normal = normal;
        mesh.vertices.push(vertex);
    }
    mesh.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// The maze walls: only the faces that touch an open cell, one quad each,
/// UV 0..1 per face, with flat shading baked into the vertex colours.
pub fn wall_mesh(maze: &Maze) -> Mesh {
    // A cell contributes at most four faces, and most contribute none.
    let mut mesh = mesh_with_capacity(maze.width * maze.height);
    let top = WALL_HEIGHT;

    for cy in 0..maze.height as i32 {
        for cx in 0..maze.width as i32 {
            if !maze.is_wall(cx, cy) {
                continue;
            }
            let (x0, z0) = (cx as f32, cy as f32);
            let (x1, z1) = (x0 + 1.0, z0 + 1.0);

            // A face exists only where the neighbour is open, so a solid block
            // of wall cells contributes nothing at all. Outside the grid
            // `is_wall` answers true, which keeps the border walls one-sided.
            if !maze.is_wall(cx + 1, cy) {
                push_face(
                    &mut mesh,
                    [
                        vec3(x1, top, z1),
                        vec3(x1, 0.0, z1),
                        vec3(x1, 0.0, z0),
                        vec3(x1, top, z0),
                    ],
                    SHADE_POS_X,
                );
            }
            if !maze.is_wall(cx - 1, cy) {
                push_face(
                    &mut mesh,
                    [
                        vec3(x0, top, z0),
                        vec3(x0, 0.0, z0),
                        vec3(x0, 0.0, z1),
                        vec3(x0, top, z1),
                    ],
                    SHADE_NEG_X,
                );
            }
            if !maze.is_wall(cx, cy + 1) {
                push_face(
                    &mut mesh,
                    [
                        vec3(x0, top, z1),
                        vec3(x0, 0.0, z1),
                        vec3(x1, 0.0, z1),
                        vec3(x1, top, z1),
                    ],
                    SHADE_POS_Z,
                );
            }
            if !maze.is_wall(cx, cy - 1) {
                push_face(
                    &mut mesh,
                    [
                        vec3(x1, top, z0),
                        vec3(x1, 0.0, z0),
                        vec3(x0, 0.0, z0),
                        vec3(x0, top, z0),
                    ],
                    SHADE_NEG_Z,
                );
            }
        }
    }
    mesh
}

/// One wall face. Corners arrive top-left, bottom-left, bottom-right,
/// top-right, so the two bottom ones take the extra floor darkening.
fn push_face(mesh: &mut Mesh, corners: [Vec3; 4], shade: f32) {
    let top = grey(shade);
    let bottom = grey(shade * FOOT_SHADE);
    push_mesh_quad(mesh, corners, [top, bottom, bottom, top]);
}

/// Floor and ceiling, one quad per open cell each, UV 0..1 per cell.
/// Returned separately so the renderer can give them their own textures.
pub fn floor_mesh(maze: &Maze) -> Mesh {
    let mut mesh = mesh_with_capacity(maze.width * maze.height);
    let color = grey(FLOOR_SHADE);
    for (cx, cy) in open_cells(maze) {
        let (x0, z0) = (cx, cy);
        let (x1, z1) = (x0 + 1.0, z0 + 1.0);
        // Seen from above: +X is right and -Z is up, so this is counter-clockwise.
        push_mesh_quad(
            &mut mesh,
            [
                vec3(x0, 0.0, z0),
                vec3(x0, 0.0, z1),
                vec3(x1, 0.0, z1),
                vec3(x1, 0.0, z0),
            ],
            [color; 4],
        );
    }
    mesh
}

pub fn ceiling_mesh(maze: &Maze) -> Mesh {
    let mut mesh = mesh_with_capacity(maze.width * maze.height);
    let color = grey(CEILING_SHADE);
    let top = WALL_HEIGHT;
    for (cx, cy) in open_cells(maze) {
        let (x0, z0) = (cx, cy);
        let (x1, z1) = (x0 + 1.0, z0 + 1.0);
        // Seen from below the winding flips, otherwise the ceiling would face
        // the sky instead of the player.
        push_mesh_quad(
            &mut mesh,
            [
                vec3(x0, top, z1),
                vec3(x0, top, z0),
                vec3(x1, top, z0),
                vec3(x1, top, z1),
            ],
            [color; 4],
        );
    }
    mesh
}

/// Open cells as world-space corners, in row order.
fn open_cells(maze: &Maze) -> impl Iterator<Item = (f32, f32)> + '_ {
    (0..maze.height as i32).flat_map(move |cy| {
        (0..maze.width as i32)
            .filter_map(move |cx| (!maze.is_wall(cx, cy)).then_some((cx as f32, cy as f32)))
    })
}

/// A unit-radius UV sphere centred on the origin, with an equirectangular UV
/// layout: u wraps around the Y axis, v runs from the south pole (v=0) to the
/// north pole (v=1). u=0.5 sits on local -Z, the forward axis, so an eyeball
/// texture with its iris at (0.5, 0.5) looks along whatever yaw the renderer
/// rotates the sphere by.
pub fn sphere_model(rings: usize, slices: usize) -> Model {
    let rings = rings.max(2);
    let slices = slices.max(3);
    let mut model = Model::new();

    // The seam column is duplicated (slices + 1 columns) because u has to run
    // 0..1 without wrapping back on itself.
    model.vertices.reserve((rings + 1) * (slices + 1));
    for ring in 0..=rings {
        let v = ring as f32 / rings as f32;
        let polar = v * std::f32::consts::PI;
        let (radius, y) = (polar.sin(), -polar.cos());
        for slice in 0..=slices {
            let u = slice as f32 / slices as f32;
            let azimuth = u * std::f32::consts::TAU;
            // sin/cos this way round puts u=0.5 on -Z and u=0.25 on +X.
            let position = vec3(azimuth.sin() * radius, y, azimuth.cos() * radius);
            model
                .vertices
                .push(Vertex::new(position.x, position.y, position.z, u, v, WHITE));
        }
    }

    let columns = slices + 1;
    for ring in 0..rings {
        for slice in 0..slices {
            let a = (ring * columns + slice) as u16;
            let b = a + 1;
            let c = b + columns as u16;
            let d = a + columns as u16;
            // At a pole the two vertices on that row coincide, so half of the
            // quad has no area: emit only the triangle that does.
            if ring != 0 {
                model.indices.extend_from_slice(&[a, b, c]);
            }
            if ring + 1 != rings {
                model.indices.extend_from_slice(&[a, c, d]);
            }
        }
    }
    model
}

/// A box as 12 triangles, centred on the origin, used by [`gun_model`] and
/// available for tests. Each face is lit separately so the silhouette reads
/// even with no shader involved.
pub fn box_model(size: Vec3, color: Color) -> Model {
    let mut model = Model::new();
    push_box(&mut model, Vec3::ZERO, size, color, AMBIENT);
    model
}

/// Append an axis-aligned box centred on `center`.
fn push_box(model: &mut Model, center: Vec3, size: Vec3, color: Color, ambient: f32) {
    let h = size * 0.5;
    let (x0, y0, z0) = (center.x - h.x, center.y - h.y, center.z - h.z);
    let (x1, y1, z1) = (center.x + h.x, center.y + h.y, center.z + h.z);

    // Top-left, bottom-left, bottom-right, top-right as seen from outside.
    let faces = [
        (
            Vec3::X,
            [
                vec3(x1, y1, z1),
                vec3(x1, y0, z1),
                vec3(x1, y0, z0),
                vec3(x1, y1, z0),
            ],
        ),
        (
            Vec3::NEG_X,
            [
                vec3(x0, y1, z0),
                vec3(x0, y0, z0),
                vec3(x0, y0, z1),
                vec3(x0, y1, z1),
            ],
        ),
        (
            Vec3::Y,
            [
                vec3(x0, y1, z0),
                vec3(x0, y1, z1),
                vec3(x1, y1, z1),
                vec3(x1, y1, z0),
            ],
        ),
        (
            Vec3::NEG_Y,
            [
                vec3(x0, y0, z1),
                vec3(x0, y0, z0),
                vec3(x1, y0, z0),
                vec3(x1, y0, z1),
            ],
        ),
        (
            Vec3::Z,
            [
                vec3(x0, y1, z1),
                vec3(x0, y0, z1),
                vec3(x1, y0, z1),
                vec3(x1, y1, z1),
            ],
        ),
        (
            Vec3::NEG_Z,
            [
                vec3(x1, y1, z0),
                vec3(x1, y0, z0),
                vec3(x0, y0, z0),
                vec3(x0, y1, z0),
            ],
        ),
    ];
    for (normal, corners) in faces {
        let shaded = lit(color, normal, ambient);
        model.push_quad(corners, [shaded; 4]);
    }
}

/// Append a prism running along Z, centred on `center`. A real cylinder costs
/// far more triangles than a barrel this small can show.
fn push_prism(
    model: &mut Model,
    center: Vec3,
    radius: f32,
    length: f32,
    sides: usize,
    color: Color,
) {
    let sides = sides.max(3);
    let (front, back) = (center.z - length * 0.5, center.z + length * 0.5);
    let ring: Vec<Vec3> = (0..sides)
        .map(|side| {
            let angle = side as f32 / sides as f32 * std::f32::consts::TAU;
            vec3(
                center.x + angle.cos() * radius,
                center.y + angle.sin() * radius,
                0.0,
            )
        })
        .collect();

    for side in 0..sides {
        let (p, q) = (ring[side], ring[(side + 1) % sides]);
        // Radial normal, taken at the middle of the face.
        let normal = (((p + q) * 0.5) - vec3(center.x, center.y, 0.0)).normalize_or_zero();
        let shaded = lit(color, normal, AMBIENT);
        model.push_quad(
            [
                vec3(p.x, p.y, back),
                vec3(p.x, p.y, front),
                vec3(q.x, q.y, front),
                vec3(q.x, q.y, back),
            ],
            [shaded; 4],
        );
    }

    // Caps as fans off vertex 0, which needs no extra centre vertex.
    push_cap(model, &ring, front, false, lit(color, Vec3::NEG_Z, AMBIENT));
    push_cap(model, &ring, back, true, lit(color, Vec3::Z, AMBIENT));
}

/// One end cap of a prism. `positive` picks the +Z end, where the ring's own
/// winding is already counter-clockwise; the -Z end has to run backwards.
fn push_cap(model: &mut Model, ring: &[Vec3], z: f32, positive: bool, color: Color) {
    let base = model.vertices.len() as u16;
    for point in ring {
        model
            .vertices
            .push(Vertex::new(point.x, point.y, z, 0.5, 0.5, color));
    }
    for step in 1..ring.len() as u16 - 1 {
        let (b, c) = if positive {
            (step, step + 1)
        } else {
            (step + 1, step)
        };
        model.indices.extend_from_slice(&[base, base + b, base + c]);
    }
}

/// A low-poly first-person blaster: +X right, +Y up, -Z forward (the way it
/// points), grip near the origin and muzzle at about -Z 0.5. Untextured, so
/// all of the shading lives in the vertex colours.
/// A tracer round: a bright elongated slug pointing along -Z, one unit long
/// and centred on the origin, so the renderer can stretch and aim it freely.
///
/// Deliberately unlit - a bullet in flight is the brightest thing in a dark
/// corridor, and shading it would only make it harder to see.
pub fn bullet_model() -> Model {
    let mut model = Model::new();
    let core = Color::new(1.0, 0.95, 0.65, 1.0);
    let glow = Color::new(1.0, 0.72, 0.25, 1.0);

    // A thin bright core inside a slightly fatter, warmer sheath reads as a
    // hot round rather than a grey stick.
    push_unlit_prism(&mut model, 0.055, 1.0, 6, glow);
    push_unlit_prism(&mut model, 0.028, 1.0, 6, core);
    model
}

/// The flash where a shot lands: a small burst of crossed quads, unlit.
pub fn impact_model() -> Model {
    let mut model = Model::new();
    let hot = Color::new(1.0, 0.88, 0.5, 1.0);
    // Three mutually perpendicular quads: from any angle at least one of them
    // faces the camera, which is enough for a flash that lasts a few frames.
    for axis in 0..3 {
        let (e1, e2) = match axis {
            0 => (Vec3::X, Vec3::Y),
            1 => (Vec3::Y, Vec3::Z),
            _ => (Vec3::Z, Vec3::X),
        };
        model.push_quad(
            [-e1 - e2, -e1 + e2, e1 + e2, e1 - e2].map(|v| v * 0.5),
            [hot; 4],
        );
    }
    model
}

/// A prism along Z that keeps its colour exactly, for things that glow.
fn push_unlit_prism(model: &mut Model, radius: f32, length: f32, sides: usize, color: Color) {
    let sides = sides.max(3);
    let (front, back) = (-length * 0.5, length * 0.5);
    let ring: Vec<Vec3> = (0..sides)
        .map(|side| {
            let angle = side as f32 / sides as f32 * std::f32::consts::TAU;
            vec3(angle.cos() * radius, angle.sin() * radius, 0.0)
        })
        .collect();
    for side in 0..sides {
        let a = ring[side];
        let b = ring[(side + 1) % sides];
        model.push_quad(
            [
                vec3(a.x, a.y, front),
                vec3(a.x, a.y, back),
                vec3(b.x, b.y, back),
                vec3(b.x, b.y, front),
            ],
            [color; 4],
        );
    }
    push_cap(model, &ring, front, false, color);
    push_cap(model, &ring, back, true, color);
}

pub fn gun_model() -> Model {
    let mut model = Model::new();

    // Light enough to read against a dark corridor: the weapon sits in an
    // unlit corner of the frame, so its own albedo has to carry it.
    let steel = Color::new(0.62, 0.65, 0.72, 1.0);
    let dark = Color::new(0.34, 0.36, 0.42, 1.0);
    let accent = Color::new(0.30, 0.95, 1.0, 1.0);

    // Grip, tilted back would need a rotation we cannot afford per box, so it
    // is a plain block hanging under the receiver.
    push_box(
        &mut model,
        vec3(0.0, -0.10, 0.04),
        vec3(0.075, 0.21, 0.095),
        dark,
        AMBIENT,
    );
    // Receiver: the bulk of the weapon.
    push_box(
        &mut model,
        vec3(0.0, 0.03, -0.10),
        vec3(0.10, 0.11, 0.34),
        steel,
        AMBIENT,
    );
    // Trigger guard stub, just enough to break the slab silhouette.
    push_box(
        &mut model,
        vec3(0.0, -0.035, -0.02),
        vec3(0.05, 0.04, 0.10),
        dark,
        AMBIENT,
    );
    // Sight rail and front post.
    push_box(
        &mut model,
        vec3(0.0, 0.10, -0.16),
        vec3(0.022, 0.035, 0.16),
        dark,
        AMBIENT,
    );
    push_box(
        &mut model,
        vec3(0.0, 0.115, -0.26),
        vec3(0.016, 0.05, 0.02),
        dark,
        AMBIENT,
    );
    // Energy cell: the one bright thing on the model, lit almost flat so it
    // looks like it is glowing rather than catching the light.
    push_box(
        &mut model,
        vec3(0.0, 0.025, 0.02),
        vec3(0.115, 0.04, 0.07),
        accent,
        0.92,
    );
    // Barrel, ending at the muzzle.
    push_prism(
        &mut model,
        vec3(0.0, 0.035, -0.385),
        0.028,
        0.30,
        8,
        Color::new(0.46, 0.49, 0.56, 1.0),
    );
    // Muzzle ring, same bright accent.
    push_prism(&mut model, vec3(0.0, 0.035, -0.515), 0.036, 0.03, 8, accent);

    model
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A grid with every cell open, the editor's worst case for floor/ceiling.
    fn open_grid(width: usize, height: usize) -> Maze {
        let mut maze = Maze::solid(width, height);
        for y in 0..height as i32 {
            for x in 0..width as i32 {
                maze.set_wall(x, y, false);
            }
        }
        maze
    }

    fn face_normal(mesh: &Mesh, triangle: usize) -> Vec3 {
        let i = triangle * 3;
        let a = mesh.vertices[mesh.indices[i] as usize].position;
        let b = mesh.vertices[mesh.indices[i + 1] as usize].position;
        let c = mesh.vertices[mesh.indices[i + 2] as usize].position;
        (b - a).cross(c - a)
    }

    #[test]
    fn solid_walls_emit_no_interior_faces() {
        // Everything is wall, so no face touches an open cell: nothing at all.
        let solid = Maze::solid(7, 7);
        let mesh = wall_mesh(&solid);
        assert!(mesh.vertices.is_empty(), "solid grid emitted geometry");

        // A 3x3 block of walls inside an open room shows only its outer shell:
        // 12 faces, never the 12 interior ones.
        let mut maze = open_grid(9, 9);
        for y in 3..6 {
            for x in 3..6 {
                maze.set_wall(x, y, true);
            }
        }
        assert_eq!(wall_mesh(&maze).vertices.len(), 12 * 4);
    }

    #[test]
    fn a_lone_wall_cell_emits_four_faces() {
        let mut maze = open_grid(5, 5);
        maze.set_wall(2, 2, true);
        let mesh = wall_mesh(&maze);
        assert_eq!(mesh.vertices.len(), 16);
        assert_eq!(mesh.indices.len(), 4 * 6);
    }

    #[test]
    fn border_walls_only_show_their_inward_faces() {
        // The ring around a 3x3 open cell: 8 wall cells, and only the 4 that
        // share an edge with the middle contribute, one face each.
        let mut maze = Maze::solid(3, 3);
        maze.set_wall(1, 1, false);
        let mesh = wall_mesh(&maze);
        assert_eq!(mesh.vertices.len(), 4 * 4);
    }

    #[test]
    fn faces_are_wound_counter_clockwise_toward_the_open_side() {
        let mut maze = open_grid(5, 5);
        maze.set_wall(2, 2, true);
        let mesh = wall_mesh(&maze);
        let centre = vec3(2.5, 0.5, 2.5);
        for triangle in 0..mesh.indices.len() / 3 {
            let normal = face_normal(&mesh, triangle);
            let i = triangle * 3;
            let point = mesh.vertices[mesh.indices[i] as usize].position;
            assert!(
                normal.dot(point - centre) > 0.0,
                "wall triangle {triangle} faces into the wall"
            );
        }
        // The floor must be visible from above and the ceiling from below.
        assert!(face_normal(&floor_mesh(&maze), 0).y > 0.0);
        assert!(face_normal(&ceiling_mesh(&maze), 0).y < 0.0);
    }

    #[test]
    fn every_index_is_in_range() {
        let mut meshes = Vec::new();
        for level in 1..=3 {
            let maze = crate::maze::generate(level);
            meshes.push(wall_mesh(&maze));
            meshes.push(floor_mesh(&maze));
            meshes.push(ceiling_mesh(&maze));
        }
        for mesh in &meshes {
            assert_eq!(mesh.indices.len() % 3, 0);
            for &index in &mesh.indices {
                assert!(
                    (index as usize) < mesh.vertices.len(),
                    "index {index} is past {} vertices",
                    mesh.vertices.len()
                );
            }
        }
    }

    #[test]
    fn meshes_fit_the_u16_index_budget() {
        const LIMIT: usize = 65536;
        let mut mazes: Vec<Maze> = (1..=3).map(crate::maze::generate).collect();
        // The editor tops out at 41x41; fully open is the worst case for the
        // floor and ceiling, and a checkerboard the worst case for the walls.
        mazes.push(open_grid(41, 41));
        let mut checker = open_grid(41, 41);
        for y in 0..41i32 {
            for x in 0..41i32 {
                checker.set_wall(x, y, (x + y) % 2 == 0);
            }
        }
        mazes.push(checker);

        for maze in &mazes {
            for mesh in [wall_mesh(maze), floor_mesh(maze), ceiling_mesh(maze)] {
                assert!(
                    mesh.vertices.len() < LIMIT,
                    "{}x{} mesh needs {} vertices, over the u16 index limit",
                    maze.width,
                    maze.height,
                    mesh.vertices.len()
                );
            }
        }
    }

    #[test]
    fn append_to_transforms_tints_and_rebases() {
        let model = box_model(vec3(1.0, 1.0, 1.0), WHITE);
        let mut mesh = mesh_with_capacity(1);
        // Something already in the mesh, so rebasing has to do real work.
        push_mesh_quad(&mut mesh, [Vec3::ZERO; 4], [WHITE; 4]);
        let before = mesh.vertices.len() as u16;

        let offset = vec3(10.0, 2.0, -3.0);
        model.append_to(&mut mesh, Mat4::from_translation(offset), WHITE);
        assert_eq!(mesh.vertices.len(), before as usize + model.vertex_count());
        for (source, moved) in model.vertices.iter().zip(&mesh.vertices[before as usize..]) {
            assert!((moved.position - (source.position + offset)).length() < 1e-5);
        }
        for (source, rebased) in model.indices.iter().zip(&mesh.indices[6..]) {
            assert_eq!(*rebased, source + before);
        }

        // A half tint halves every channel of every vertex.
        let mut tinted = mesh_with_capacity(1);
        let half = Color::new(0.5, 0.5, 0.5, 1.0);
        model.append_to(&mut tinted, Mat4::IDENTITY, half);
        for (source, out) in model.vertices.iter().zip(&tinted.vertices) {
            for channel in 0..3 {
                let expected = (source.color[channel] as f32 * 0.5) as u8;
                assert_eq!(out.color[channel], expected);
            }
            assert_eq!(out.color[3], source.color[3]);
        }
    }

    #[test]
    fn maze_faces_carry_their_outward_normals() {
        let mut maze = open_grid(5, 5);
        maze.set_wall(2, 2, true);
        let centre = vec3(2.5, 0.5, 2.5);
        for v in &wall_mesh(&maze).vertices {
            let n = v.normal.truncate();
            assert!((n.length() - 1.0).abs() < 1e-5, "unit normal");
            assert!(n.dot(v.position - centre) > 0.0, "points out of the wall");
        }
        assert!(floor_mesh(&maze).vertices.iter().all(|v| v.normal.y > 0.99));
        assert!(ceiling_mesh(&maze).vertices.iter().all(|v| v.normal.y < -0.99));
    }

    #[test]
    fn append_to_turns_normals_and_keeps_w() {
        let mut model = Model::new();
        let mut v = Vertex::new(0.0, 0.0, 0.0, 0.0, 0.0, WHITE);
        v.normal = vec4(0.0, 0.0, -1.0, 1.0);
        model.vertices.push(v);
        let mut mesh = mesh_with_capacity(1);
        // A quarter turn about Y takes -Z to -X.
        model.append_to(&mut mesh, Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2), WHITE);
        let n = mesh.vertices[0].normal;
        assert!((n.truncate() - Vec3::NEG_X).length() < 1e-5, "{n}");
        assert_eq!(n.w, 1.0, "w is user data and passes through");
    }

    #[test]
    fn sphere_vertices_sit_on_the_unit_sphere() {
        let sphere = sphere_model(12, 18);
        for vertex in &sphere.vertices {
            assert!(
                (vertex.position.length() - 1.0).abs() < 1e-5,
                "radius {} is not 1",
                vertex.position.length()
            );
        }
        for &index in &sphere.indices {
            assert!((index as usize) < sphere.vertices.len());
        }
        // Outward winding: every triangle's normal points away from the centre.
        for triangle in sphere.indices.chunks_exact(3) {
            let a = sphere.vertices[triangle[0] as usize].position;
            let b = sphere.vertices[triangle[1] as usize].position;
            let c = sphere.vertices[triangle[2] as usize].position;
            let normal = (b - a).cross(c - a);
            assert!(
                normal.dot((a + b + c) / 3.0) > 0.0,
                "inward-facing triangle"
            );
        }
    }

    #[test]
    fn sphere_puts_u_half_on_the_forward_axis() {
        let sphere = sphere_model(16, 24);
        // The iris of the eyeball texture lives at (0.5, 0.5), and forward is
        // local -Z, so the vertex nearest -Z must carry u = 0.5.
        let nearest = sphere
            .vertices
            .iter()
            .min_by(|a, b| {
                let da = (a.position - Vec3::NEG_Z).length();
                let db = (b.position - Vec3::NEG_Z).length();
                da.partial_cmp(&db).unwrap()
            })
            .unwrap();
        assert!((nearest.uv.x - 0.5).abs() < 1e-5, "u is {}", nearest.uv.x);
        assert!((nearest.uv.y - 0.5).abs() < 1e-5, "v is {}", nearest.uv.y);
        // And v runs south pole to north pole.
        let top = sphere.vertices.last().unwrap();
        assert!(top.position.y > 0.99 && (top.uv.y - 1.0).abs() < 1e-5);
        assert!(sphere.vertices[0].position.y < -0.99);
    }

    #[test]
    fn box_model_is_twelve_triangles() {
        let cube = box_model(vec3(2.0, 4.0, 6.0), WHITE);
        assert_eq!(cube.triangle_count(), 12);
        assert_eq!(cube.vertex_count(), 24);
        // Centred on the origin, so the extents are half the size each way.
        let far = cube
            .vertices
            .iter()
            .fold(Vec3::ZERO, |acc, v| acc.max(v.position.abs()));
        assert!((far - vec3(1.0, 2.0, 3.0)).length() < 1e-5);
        // Faces must differ in brightness or the box reads as a flat blob.
        let tones: std::collections::HashSet<[u8; 4]> =
            cube.vertices.iter().map(|v| v.color).collect();
        assert!(tones.len() >= 4, "only {} distinct face tones", tones.len());
    }

    #[test]
    fn gun_points_forward_and_stays_cheap() {
        let gun = gun_model();
        assert!(
            gun.triangle_count() <= 400,
            "gun is {} triangles",
            gun.triangle_count()
        );
        let muzzle = gun
            .vertices
            .iter()
            .map(|v| v.position.z)
            .fold(f32::INFINITY, f32::min);
        assert!((muzzle + 0.5).abs() < 0.08, "muzzle sits at z {muzzle}");
        // The grip is the low point and it hangs near the origin, not out front.
        let lowest = gun
            .vertices
            .iter()
            .min_by(|a, b| a.position.y.partial_cmp(&b.position.y).unwrap())
            .unwrap();
        assert!(lowest.position.z > -0.2, "the grip drifted forward");
    }
}
