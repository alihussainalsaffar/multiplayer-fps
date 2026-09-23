//! Per-texture vertex batches, rebuilt every frame without allocating.
//!
//! macroquad has no per-draw transform worth using and a draw call per
//! object would cost far more than stamping vertices on the CPU, so
//! everything that moves is baked into a few big meshes, one per texture.
//! A mesh is capped below the u16 index limit and the draw-call buffer the
//! client reserves (65536 vertices, 98304 indices); when one fills, the batch
//! moves on to another chunk. Chunks are kept between frames, so after the
//! first busy frame nothing is allocated again.

use macroquad::models::{draw_mesh, Mesh, Vertex};
use macroquad::prelude::*;

/// Kept a little under the draw-call buffer (65536 / 98304) so macroquad
/// never has to truncate or split a mesh itself.
pub const CHUNK_VERTICES: usize = 60_000;
pub const CHUNK_INDICES: usize = 90_000;

pub struct Batch {
    chunks: Vec<Mesh>,
    active: usize,
    texture: Option<Texture2D>,
}

impl Batch {
    pub fn new(texture: Option<Texture2D>) -> Batch {
        Batch {
            chunks: vec![empty_mesh(texture.clone())],
            active: 0,
            texture,
        }
    }

    pub fn clear(&mut self) {
        for chunk in &mut self.chunks[..=self.active] {
            chunk.vertices.clear();
            chunk.indices.clear();
        }
        self.active = 0;
    }

    /// The mesh to append `vertices`/`indices` more to, moving to a fresh
    /// chunk when the current one would overflow.
    pub fn room(&mut self, vertices: usize, indices: usize) -> &mut Mesh {
        let chunk = &self.chunks[self.active];
        if !chunk.vertices.is_empty()
            && (chunk.vertices.len() + vertices > CHUNK_VERTICES
                || chunk.indices.len() + indices > CHUNK_INDICES)
        {
            self.active += 1;
            if self.active == self.chunks.len() {
                self.chunks.push(empty_mesh(self.texture.clone()));
            }
        }
        &mut self.chunks[self.active]
    }

    #[cfg(test)]
    fn is_empty(&self) -> bool {
        self.chunks[0].vertices.is_empty()
    }

    pub fn vertex_count(&self) -> usize {
        self.chunks[..=self.active]
            .iter()
            .map(|c| c.vertices.len())
            .sum()
    }

    #[cfg(test)]
    pub fn largest_chunk(&self) -> usize {
        self.chunks
            .iter()
            .map(|c| c.vertices.len())
            .max()
            .unwrap_or(0)
    }

    #[cfg(test)]
    pub fn chunk_count(&self) -> usize {
        if self.is_empty() {
            0
        } else {
            self.active + 1
        }
    }

    /// Submit every non-empty chunk. Needs a graphics context.
    pub fn draw(&self) {
        for chunk in &self.chunks[..=self.active] {
            if !chunk.vertices.is_empty() {
                draw_mesh(chunk);
            }
        }
    }
}

fn empty_mesh(texture: Option<Texture2D>) -> Mesh {
    Mesh {
        vertices: Vec::new(),
        indices: Vec::new(),
        texture,
    }
}

/// A sub-rectangle of a texture, in UV units.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect4 {
    pub u0: f32,
    pub v0: f32,
    pub u1: f32,
    pub v1: f32,
}

pub fn rgba(c: [f32; 4]) -> [u8; 4] {
    c.map(|x| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
}

fn vertex(position: Vec3, u: f32, v: f32, color: [u8; 4], normal: Vec4) -> Vertex {
    Vertex {
        position,
        uv: vec2(u, v),
        color,
        normal,
    }
}

/// One quad from four corners (counter-clockwise from the top-left as seen
/// from the front), mapped onto `uv`.
pub fn quad(mesh: &mut Mesh, corners: [Vec3; 4], uv: Rect4, color: [u8; 4], normal: Vec4) {
    let base = mesh.vertices.len() as u16;
    let uvs = [
        (uv.u0, uv.v0),
        (uv.u0, uv.v1),
        (uv.u1, uv.v1),
        (uv.u1, uv.v0),
    ];
    for (corner, (u, v)) in corners.into_iter().zip(uvs) {
        mesh.vertices.push(vertex(corner, u, v, color, normal));
    }
    mesh.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// A camera-facing square of half-size `size`, rotated by `angle` in the
/// view plane. `right`/`up` are the camera's axes.
#[allow(clippy::too_many_arguments)]
pub fn billboard(
    mesh: &mut Mesh,
    center: Vec3,
    right: Vec3,
    up: Vec3,
    size: f32,
    angle: f32,
    uv: Rect4,
    color: [u8; 4],
) {
    let (s, c) = angle.sin_cos();
    let r = (right * c + up * s) * size;
    let u = (up * c - right * s) * size;
    quad(
        mesh,
        [
            center - r + u,
            center - r - u,
            center + r - u,
            center + r + u,
        ],
        uv,
        color,
        Vec4::ZERO,
    );
}

/// A flat strip from `a` to `b` turned to face `eye` as well as a line can:
/// how tracers, beams and vector lines get width without real geometry.
/// Widths and colours may differ at the two ends (tapers and fades). The
/// texture's u runs across the strip, so a soft profile gives soft edges.
#[allow(clippy::too_many_arguments)]
pub fn ribbon(
    mesh: &mut Mesh,
    a: Vec3,
    b: Vec3,
    eye: Vec3,
    width: (f32, f32),
    uv: Rect4,
    color_a: [u8; 4],
    color_b: [u8; 4],
) {
    let along = b - a;
    let mid = (a + b) * 0.5;
    let side = along.cross(eye - mid).normalize_or_zero();
    if side == Vec3::ZERO {
        return;
    }
    let (wa, wb) = (side * width.0 * 0.5, side * width.1 * 0.5);
    let base = mesh.vertices.len() as u16;
    let vm = (uv.v0 + uv.v1) * 0.5;
    mesh.vertices
        .push(vertex(a - wa, uv.u0, vm, color_a, Vec4::ZERO));
    mesh.vertices
        .push(vertex(a + wa, uv.u1, vm, color_a, Vec4::ZERO));
    mesh.vertices
        .push(vertex(b + wb, uv.u1, vm, color_b, Vec4::ZERO));
    mesh.vertices
        .push(vertex(b - wb, uv.u0, vm, color_b, Vec4::ZERO));
    mesh.indices
        .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
}

/// A flat square lying in the plane with normal `normal`, rotated by
/// `angle` within it: decals and floor rings.
pub fn flat(
    mesh: &mut Mesh,
    center: Vec3,
    normal: Vec3,
    size: f32,
    angle: f32,
    uv: Rect4,
    color: [u8; 4],
) {
    flat_rect(mesh, center, normal, (size, size), angle, uv, color);
}

/// Like [`flat`] with separate half-extents: `half.0` along the rotated
/// in-plane axis, `half.1` across it. Angle 0 lies along `normal x helper`,
/// the same basis `effects::angle_in_plane` measures in.
pub fn flat_rect(
    mesh: &mut Mesh,
    center: Vec3,
    normal: Vec3,
    half: (f32, f32),
    angle: f32,
    uv: Rect4,
    color: [u8; 4],
) {
    let helper = if normal.y.abs() > 0.9 {
        Vec3::X
    } else {
        Vec3::Y
    };
    let t = normal.cross(helper).normalize();
    let b = normal.cross(t);
    let (s, c) = angle.sin_cos();
    let r = (t * c + b * s) * half.0;
    let u = (b * c - t * s) * half.1;
    quad(
        mesh,
        [
            center - r + u,
            center - r - u,
            center + r - u,
            center + r + u,
        ],
        uv,
        color,
        Vec4::ZERO,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_batch_splits_into_chunks_below_the_index_limit() {
        let mut batch = Batch::new(None);
        let white = rgba([1.0; 4]);
        let whole = Rect4 {
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
        };
        // 40k quads: 160k vertices, far past one u16 mesh.
        for i in 0..40_000 {
            let mesh = batch.room(4, 6);
            let p = vec3(i as f32, 0.0, 0.0);
            quad(mesh, [p; 4], whole, white, Vec4::ZERO);
        }
        assert_eq!(batch.vertex_count(), 160_000);
        assert!(batch.chunk_count() >= 3);
        for chunk in &batch.chunks[..batch.chunk_count()] {
            assert!(chunk.vertices.len() <= CHUNK_VERTICES);
            assert!(chunk.indices.len() <= CHUNK_INDICES);
            assert!(chunk
                .indices
                .iter()
                .all(|&i| (i as usize) < chunk.vertices.len()));
        }
        // Clearing keeps the chunks' buffers for the next frame.
        let capacity = batch.chunks[0].vertices.capacity();
        batch.clear();
        assert!(batch.is_empty());
        assert_eq!(batch.chunk_count(), 0);
        assert_eq!(batch.chunks[0].vertices.capacity(), capacity);
    }

    #[test]
    fn a_ribbon_faces_the_eye() {
        let mut mesh = empty_mesh(None);
        let whole = Rect4 {
            u0: 0.0,
            v0: 0.0,
            u1: 1.0,
            v1: 1.0,
        };
        let eye = vec3(0.0, 0.0, 5.0);
        ribbon(
            &mut mesh,
            vec3(-1.0, 0.0, 0.0),
            vec3(1.0, 0.0, 0.0),
            eye,
            (0.2, 0.2),
            whole,
            [255; 4],
            [255; 4],
        );
        assert_eq!(mesh.vertices.len(), 4);
        // Seen from +Z, the strip spreads along Y, not Z.
        let spread = mesh.vertices[1].position - mesh.vertices[0].position;
        assert!(spread.y.abs() > 0.19 && spread.z.abs() < 1e-5, "{spread}");
        // Pointing straight at the eye it degenerates and is skipped.
        let mut mesh = empty_mesh(None);
        ribbon(
            &mut mesh,
            Vec3::ZERO,
            vec3(0.0, 0.0, 1.0),
            eye,
            (0.2, 0.2),
            whole,
            [255; 4],
            [255; 4],
        );
        assert!(mesh.vertices.is_empty());
    }
}
