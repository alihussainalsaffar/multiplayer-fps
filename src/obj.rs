//! A Wavefront OBJ/MTL reader, big enough for downloaded models and no bigger.
//!
//! macroquad has no model loader and the project takes no dependency for one,
//! so this is the whole path from `.obj` text to a [`Model`] the renderer
//! already knows how to draw. It reads the subset of the format exporters
//! actually emit; an unknown directive is skipped rather than refused,
//! because real files in the wild carry plenty of noise.
//!
//! Two things a macroquad `Mesh` cannot carry are baked into the vertex
//! colours here instead: the material's diffuse colour, and the same fake
//! directional light [`crate::mesh3d`] bakes into its own models, so a
//! downloaded mesh does not look flat standing next to a generated one.

use std::collections::HashMap;

use macroquad::models::Vertex;
use macroquad::prelude::*;

use crate::mesh3d::Model;

/// Brightness of a face turned away from the fake light. Kept in step with
/// `mesh3d`'s own `AMBIENT`, which is private to that module; a loaded model
/// has to sit under the same light as the generated ones or it reads as a
/// cut-out.
const AMBIENT: f32 = 0.62;

/// macroquad indexes with `u16`, so this is the hard ceiling for one model.
const MAX_VERTICES: usize = 65536;

/// Where [`load_groups`] puts faces that come before any `g`.
const DEFAULT_GROUP: &str = "default";

/// What an OBJ told us, beyond the geometry itself.
#[derive(Clone, Debug)]
pub struct ObjInfo {
    /// Axis-aligned bounds of the raw model, before any normalising.
    pub min: Vec3,
    pub max: Vec3,
    pub triangles: usize,
    /// True when at least one face *referenced* a `vn`. A file that lists
    /// normals its faces never use is shaded from winding like any other.
    pub had_normals: bool,
    /// Likewise for `vt`: what matters is whether the faces use them.
    pub had_uvs: bool,
    /// `map_Kd` names seen in the MTL, in first-seen order.
    pub textures: Vec<String>,
}

pub struct Loaded {
    pub model: Model,
    pub info: ObjInfo,
}

/// Which axis of the source model points up. Exporters disagree: Blender and
/// most CAD tools are Z-up, game engines are Y-up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Axis {
    X,
    Y,
    Z,
}

/// Parse an OBJ, with an optional MTL for its material colours.
/// `obj` and `mtl` are the file contents, not paths, so the caller can
/// `include_bytes!` them and the models ship inside the binary.
///
/// Fails on an empty or broken file rather than drawing garbage: no vertices,
/// no faces, an index out of range, a number that will not parse, or more
/// unique vertices than a `u16` index buffer can address.
pub fn load(obj: &str, mtl: Option<&str>) -> Result<Loaded, String> {
    let parsed = parse(obj, mtl, false)?;
    // Unsplit, every face went to the one builder, so there is exactly one.
    let Some((_, builder)) = parsed.groups.into_iter().next() else {
        return Err("obj has no faces (no `f` lines)".to_string());
    };
    Ok(Loaded {
        info: ObjInfo {
            min: builder.min,
            max: builder.max,
            triangles: builder.triangles,
            had_normals: parsed.had_normals,
            had_uvs: parsed.had_uvs,
            textures: parsed.textures,
        },
        model: builder.model,
    })
}

/// One `g` group of an OBJ, with its own geometry and bounds.
pub struct Group {
    pub name: String,
    pub model: Model,
    /// Axis-aligned bounds of this group alone, in the file's raw space.
    pub min: Vec3,
    pub max: Vec3,
}

/// Like [`load`], but split by `g` group, in first-seen order. Faces before
/// any `g` go into a group named "default"; a group named twice is one group;
/// a group with no faces is dropped. Each group is its own index buffer, so
/// the `u16` ceiling applies per group.
///
/// Vertices are shaded exactly as [`load`] shades them - same material, same
/// fake light, same UV flip - because the two share one parser.
pub fn load_groups(obj: &str, mtl: Option<&str>) -> Result<Vec<Group>, String> {
    let parsed = parse(obj, mtl, true)?;
    Ok(parsed
        .groups
        .into_iter()
        .map(|(name, builder)| Group {
            name,
            min: builder.min,
            max: builder.max,
            model: builder.model,
        })
        .collect())
}

/// What one pass over an OBJ produced, before it is shaped into a
/// [`Loaded`] or a list of [`Group`]s. Holds only groups that got a face.
struct Parsed {
    groups: Vec<(String, Builder)>,
    had_normals: bool,
    had_uvs: bool,
    textures: Vec<String>,
}

/// The one OBJ parser behind [`load`] and [`load_groups`]. With `split` off,
/// `g` is ignored and every face lands in a single builder.
fn parse(obj: &str, mtl: Option<&str>, split: bool) -> Result<Parsed, String> {
    let (materials, textures) = match mtl {
        Some(text) => parse_mtl(text)?,
        None => (HashMap::new(), Vec::new()),
    };

    let mut positions: Vec<Vec3> = Vec::new();
    // Parallel to `positions`: the optional per-vertex colour some exporters
    // append to a `v` line, as a multiplier. White for the usual case.
    let mut tints: Vec<Vec3> = Vec::new();
    let mut uvs: Vec<Vec2> = Vec::new();
    let mut normals: Vec<Vec3> = Vec::new();

    // Materials are flattened to a palette of colours the moment they are
    // named, so a vertex key can hold a small integer instead of a string.
    // Slot 0 is the default for faces that appear before any `usemtl`.
    let mut palette: Vec<Color> = vec![WHITE];
    let mut slots: HashMap<String, u32> = HashMap::new();
    let mut material: u32 = 0;

    // Positions, uvs and normals are file-global in OBJ, so only the output
    // is split: each group de-duplicates into its own vertex list.
    let mut groups: Vec<(String, Builder)> = vec![(DEFAULT_GROUP.to_string(), Builder::new())];
    let mut current = 0;
    let mut had_normals = false;
    let mut had_uvs = false;

    for (offset, raw) in obj.lines().enumerate() {
        let line = offset + 1;
        let text = raw.trim();
        // `#comment` with no space is legal, so test the character not a word.
        if text.is_empty() || text.starts_with('#') {
            continue;
        }
        let mut words = text.split_whitespace();
        let Some(directive) = words.next() else {
            continue;
        };
        let rest: Vec<&str> = words.collect();

        match directive {
            "v" => {
                positions.push(triple(&rest, line, "v")?);
                // Kenney's exports write `v x y z r g b`. Three extra floats
                // are a per-vertex colour, which multiplies the material's;
                // anything else trailing (a `w`) is not ours to interpret.
                tints.push(if rest.len() == 6 {
                    triple(&rest[3..], line, "v")?
                } else {
                    Vec3::ONE
                });
            }
            "vn" => normals.push(triple(&rest, line, "vn")?),
            "vt" => {
                let u = number(rest.first().copied().unwrap_or(""), line)?;
                // v is optional, and OBJ's origin is bottom-left while a
                // macroquad texture samples from the top, so flip it here
                // instead of asking every caller to.
                let v = match rest.get(1) {
                    Some(word) => number(word, line)?,
                    None => 0.0,
                };
                uvs.push(vec2(u, 1.0 - v));
            }
            "usemtl" => {
                let name = rest.first().copied().unwrap_or("");
                // An unknown material is white rather than an error: models
                // often ship referencing an MTL that was never downloaded.
                material = *slots.entry(name.to_string()).or_insert_with(|| {
                    palette.push(materials.get(name).copied().unwrap_or(WHITE));
                    (palette.len() - 1) as u32
                });
            }
            "g" if split => {
                // `g a b` puts a face in both groups; nothing we load does
                // that, so the whole list is taken as one name. A bare `g`
                // returns to the default group, as the format says.
                let name = if rest.is_empty() {
                    DEFAULT_GROUP.to_string()
                } else {
                    rest.join(" ")
                };
                current = match groups.iter().position(|(seen, _)| *seen == name) {
                    Some(index) => index,
                    None => {
                        groups.push((name, Builder::new()));
                        groups.len() - 1
                    }
                };
            }
            "f" => {
                let source = Source {
                    positions: &positions,
                    tints: &tints,
                    uvs: &uvs,
                    normals: &normals,
                };
                let mut refs = Vec::with_capacity(rest.len());
                for word in &rest {
                    refs.push(parse_ref(word, &source, line)?);
                }
                if refs.len() < 3 {
                    return Err(format!(
                        "line {line}: face has {} vertices, need at least 3",
                        refs.len()
                    ));
                }
                had_uvs |= refs.iter().any(|r| r.uv.is_some());
                had_normals |= refs.iter().any(|r| r.normal.is_some());
                groups[current]
                    .1
                    .face(&source, &refs, material, palette[material as usize])?;
            }
            // `mtllib` is handled by the caller passing the text in, and
            // `o`/`s` (and `g` when not splitting) only matter to a renderer
            // that keeps groups apart.
            _ => {}
        }
    }

    if positions.is_empty() {
        return Err("obj has no vertices (no `v` lines)".to_string());
    }
    groups.retain(|(_, builder)| builder.triangles > 0);
    if groups.is_empty() {
        return Err("obj has no faces (no `f` lines)".to_string());
    }

    Ok(Parsed {
        groups,
        had_normals,
        had_uvs,
        textures,
    })
}

/// Scale and translate a model so it stands on y = 0, is centred on x/z, and
/// is exactly `height` tall.
///
/// `up` names the up axis of the *source* file; afterwards up is always +Y.
/// x and z take the same scale factor as y, so nothing is distorted. `info`
/// must be the one [`load`] returned for this model.
pub fn normalise(model: &mut Model, info: &ObjInfo, height: f32, up: Axis) {
    // Every rotation here is a signed axis permutation, so rotating the two
    // corners of the raw box still spans the rotated box: no second pass over
    // the vertices just to find the new bounds.
    let (a, b) = (rotate(info.min, up), rotate(info.max, up));
    let (min, max) = (a.min(b), a.max(b));
    let size = max - min;
    // A perfectly flat model has no height to scale to; leave its size alone
    // rather than dividing by zero.
    let scale = if size.y > f32::EPSILON {
        height / size.y
    } else {
        1.0
    };
    // x/z about the box midpoint, y about the bottom so the model stands.
    let origin = vec3((min.x + max.x) * 0.5, min.y, (min.z + max.z) * 0.5);

    for vertex in &mut model.vertices {
        vertex.position = (rotate(vertex.position, up) - origin) * scale;
        // The rotation is orthonormal and the scale uniform, so a normal just
        // rotates with the vertex and stays unit length.
        let normal = rotate(vertex.normal.truncate(), up);
        vertex.normal = normal.extend(vertex.normal.w);
    }
}

/// Turn the model's up axis onto +Y. These are proper rotations, det = +1: an
/// axis swap like `(x, y, z) -> (x, z, y)` lands in the same place but flips
/// handedness, which mirrors the model and inverts its winding.
fn rotate(p: Vec3, up: Axis) -> Vec3 {
    match up {
        Axis::Y => p,
        // A quarter turn about X: +Z -> +Y, +Y -> -Z.
        Axis::Z => vec3(p.x, p.z, -p.y),
        // A quarter turn about Z: +X -> +Y, +Y -> -X.
        Axis::X => vec3(-p.y, p.x, p.z),
    }
}

/// The same fake directional light `mesh3d` bakes into its own models,
/// repeated because `mesh3d::lit` is private to that module.
fn lit(color: Color, normal: Vec3) -> Color {
    let light = vec3(0.35, 0.86, 0.37).normalize();
    let lambert = normal.normalize_or_zero().dot(light).max(0.0);
    let level = AMBIENT + (1.0 - AMBIENT) * lambert;
    Color::new(color.r * level, color.g * level, color.b * level, color.a)
}

/// The lists a face can point into, plus the per-vertex tints.
struct Source<'a> {
    positions: &'a [Vec3],
    tints: &'a [Vec3],
    uvs: &'a [Vec2],
    normals: &'a [Vec3],
}

/// One `v`, `v/vt`, `v//vn` or `v/vt/vn` reference, already resolved to
/// zero-based offsets.
#[derive(Clone, Copy)]
struct Ref {
    position: usize,
    uv: Option<usize>,
    normal: Option<usize>,
}

/// Identity of a vertex for de-duplication.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Key {
    position: u32,
    uv: u32,
    normal: u32,
    material: u32,
    /// Only used when the face carries no `vn`. Its shading then comes from
    /// the winding, and merging two differently-facing triangles that share a
    /// corner would hand one of them the other's brightness - which is
    /// exactly how a flat-shaded cube loses its edges.
    face: [i32; 3],
}

const NONE: u32 = u32::MAX;

struct Builder {
    model: Model,
    lookup: HashMap<Key, u16>,
    triangles: usize,
    min: Vec3,
    max: Vec3,
}

impl Builder {
    fn new() -> Builder {
        Builder {
            model: Model::new(),
            lookup: HashMap::new(),
            triangles: 0,
            min: Vec3::splat(f32::INFINITY),
            max: Vec3::splat(f32::NEG_INFINITY),
        }
    }

    /// Emit one face as a triangle fan. Correct for the convex polygons OBJ
    /// exporters emit, and there is no cheap way to do better for the rest.
    fn face(
        &mut self,
        source: &Source,
        refs: &[Ref],
        material: u32,
        color: Color,
    ) -> Result<(), String> {
        for step in 1..refs.len() - 1 {
            let corners = [refs[0], refs[step], refs[step + 1]];
            let points = corners.map(|corner| source.positions[corner.position]);
            // Winding gives the normal for a file that brought none.
            let face = (points[1] - points[0])
                .cross(points[2] - points[0])
                .normalize_or_zero();

            let mut triangle = [0u16; 3];
            for ((slot, corner), position) in triangle.iter_mut().zip(corners).zip(points) {
                let normal = corner.normal.map_or(face, |index| source.normals[index]);
                let key = Key {
                    position: corner.position as u32,
                    uv: corner.uv.map_or(NONE, |index| index as u32),
                    normal: corner.normal.map_or(NONE, |index| index as u32),
                    material,
                    face: if corner.normal.is_some() {
                        [0; 3]
                    } else {
                        quantise(face)
                    },
                };
                let uv = corner.uv.map_or(Vec2::ZERO, |index| source.uvs[index]);
                let tint = source.tints[corner.position];
                let tinted = Color::new(
                    color.r * tint.x,
                    color.g * tint.y,
                    color.b * tint.z,
                    color.a,
                );
                *slot = self.vertex(key, position, uv, normal, tinted)?;
            }
            self.model.indices.extend_from_slice(&triangle);
            self.triangles += 1;
        }
        Ok(())
    }

    /// Index of this vertex, pushing it only if it is new.
    fn vertex(
        &mut self,
        key: Key,
        position: Vec3,
        uv: Vec2,
        normal: Vec3,
        color: Color,
    ) -> Result<u16, String> {
        if let Some(&index) = self.lookup.get(&key) {
            return Ok(index);
        }
        if self.model.vertices.len() >= MAX_VERTICES {
            return Err(format!(
                "obj has more than {MAX_VERTICES} unique vertices, which macroquad's u16 \
                 index buffer cannot address - pick a lower-poly model"
            ));
        }
        let index = self.model.vertices.len() as u16;
        self.min = self.min.min(position);
        self.max = self.max.max(position);
        self.model.vertices.push(Vertex {
            position,
            uv,
            color: lit(color, normal).into(),
            normal: normal.extend(0.0),
        });
        self.lookup.insert(key, index);
        Ok(index)
    }
}

/// A face normal rounded onto a grid, so two triangles lying in the same
/// plane hash alike despite the last bit or two of a cross product.
fn quantise(normal: Vec3) -> [i32; 3] {
    [
        (normal.x * 1024.0).round() as i32,
        (normal.y * 1024.0).round() as i32,
        (normal.z * 1024.0).round() as i32,
    ]
}

fn parse_ref(word: &str, source: &Source, line: usize) -> Result<Ref, String> {
    let mut parts = word.split('/');
    let position = resolve(
        parts.next().unwrap_or(""),
        source.positions.len(),
        "vertex",
        line,
    )?;
    // `v//vn` leaves the middle field empty, which is how a face says it has
    // a normal but no texture coordinate.
    let uv = match parts.next() {
        Some(field) if !field.is_empty() => Some(resolve(
            field,
            source.uvs.len(),
            "texture coordinate",
            line,
        )?),
        _ => None,
    };
    let normal = match parts.next() {
        Some(field) if !field.is_empty() => {
            Some(resolve(field, source.normals.len(), "normal", line)?)
        }
        _ => None,
    };
    Ok(Ref {
        position,
        uv,
        normal,
    })
}

/// One index field, 1-based, or negative counting back from the end of the
/// list *so far*. Negatives are common in exported files and silently produce
/// garbage geometry if they are read as positives.
fn resolve(field: &str, len: usize, what: &str, line: usize) -> Result<usize, String> {
    let raw: i32 = field
        .parse()
        .map_err(|_| format!("line {line}: `{field}` is not a valid {what} index"))?;
    let index = if raw < 0 {
        len as i64 + i64::from(raw)
    } else {
        i64::from(raw) - 1
    };
    if index < 0 || index as usize >= len {
        return Err(format!(
            "line {line}: {what} index {raw} is out of range, the file has {len} so far"
        ));
    }
    Ok(index as usize)
}

fn number(word: &str, line: usize) -> Result<f32, String> {
    word.parse()
        .map_err(|_| format!("line {line}: `{word}` is not a number"))
}

/// The first three numbers of a directive. Trailing fields are left alone:
/// they are a `w`, or a vertex colour the caller reads separately.
fn triple(words: &[&str], line: usize, directive: &str) -> Result<Vec3, String> {
    if words.len() < 3 {
        return Err(format!(
            "line {line}: `{directive}` needs three numbers, got {}",
            words.len()
        ));
    }
    Ok(vec3(
        number(words[0], line)?,
        number(words[1], line)?,
        number(words[2], line)?,
    ))
}

/// Material colours by name, plus every `map_Kd` in first-seen order.
fn parse_mtl(text: &str) -> Result<(HashMap<String, Color>, Vec<String>), String> {
    let mut materials: HashMap<String, Color> = HashMap::new();
    let mut textures: Vec<String> = Vec::new();
    let mut current: Option<String> = None;

    for (offset, raw) in text.lines().enumerate() {
        let line = offset + 1;
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut words = trimmed.split_whitespace();
        let Some(directive) = words.next() else {
            continue;
        };
        let rest: Vec<&str> = words.collect();

        match directive {
            "newmtl" => {
                let Some(name) = rest.first() else { continue };
                materials.insert((*name).to_string(), WHITE);
                current = Some((*name).to_string());
            }
            "Kd" => {
                let Some(color) = current.as_ref().and_then(|name| materials.get_mut(name)) else {
                    continue;
                };
                // One value is a grey, three are rgb. Anything else is noise.
                match rest.len() {
                    1 => {
                        let level = number(rest[0], line)?;
                        color.r = level;
                        color.g = level;
                        color.b = level;
                    }
                    n if n >= 3 => {
                        color.r = number(rest[0], line)?;
                        color.g = number(rest[1], line)?;
                        color.b = number(rest[2], line)?;
                    }
                    _ => {}
                }
            }
            // `d` is opacity and `Tr` is its complement; exporters emit either.
            "d" | "Tr" => {
                let Some(color) = current.as_ref().and_then(|name| materials.get_mut(name)) else {
                    continue;
                };
                if let Some(word) = rest.first() {
                    let value = number(word, line)?;
                    color.a = if directive == "d" { value } else { 1.0 - value };
                }
            }
            "map_Kd" => {
                // The name is last: everything before it is `-o`/`-s`/`-bm`
                // style options this renderer has no use for.
                if let Some(name) = rest.last() {
                    if !textures.iter().any(|seen| seen == name) {
                        textures.push((*name).to_string());
                    }
                }
            }
            _ => {}
        }
    }
    Ok((materials, textures))
}

#[cfg(test)]
mod tests {
    use super::*;

    const TRIANGLE: &str = "\
# one triangle, nothing else
o thing
g thing
s off
v 0 0 0
v 1 0 0
v 0 1 0
f 1 2 3
";

    /// Position of the vertex nearest `target`, so tests do not depend on the
    /// order vertices happen to be emitted in.
    fn nearest(model: &Model, target: Vec3) -> Vec3 {
        model
            .vertices
            .iter()
            .map(|v| v.position)
            .min_by(|a, b| {
                (*a - target)
                    .length()
                    .partial_cmp(&(*b - target).length())
                    .unwrap()
            })
            .unwrap()
    }

    fn bounds(model: &Model) -> (Vec3, Vec3) {
        model.vertices.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(min, max), v| (min.min(v.position), max.max(v.position)),
        )
    }

    #[test]
    fn minimal_triangle_parses() {
        let loaded = load(TRIANGLE, None).expect("parses");
        assert_eq!(loaded.model.vertices.len(), 3);
        assert_eq!(loaded.model.indices.len(), 3);
        assert_eq!(loaded.info.triangles, 1);
        assert!(!loaded.info.had_normals);
        assert!(!loaded.info.had_uvs);
        assert!(loaded.info.textures.is_empty());
        assert_eq!(loaded.info.min, Vec3::ZERO);
        assert_eq!(loaded.info.max, vec3(1.0, 1.0, 0.0));
        // No normals in the file, so the winding has to supply one.
        for vertex in &loaded.model.vertices {
            assert!((vertex.normal.truncate() - Vec3::Z).length() < 1e-5);
        }
    }

    #[test]
    fn polygons_triangulate_as_a_fan() {
        let quad =
            load("v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3 4\n", None).expect("quad parses");
        assert_eq!(quad.info.triangles, 2);
        assert_eq!(quad.model.indices.len(), 6);
        // A fan off corner 0 reuses the four corners and invents nothing.
        assert_eq!(quad.model.vertices.len(), 4);

        let pentagon = load(
            "v 0 0 0\nv 2 0 0\nv 3 2 0\nv 1 3 0\nv -1 2 0\nf 1 2 3 4 5\n",
            None,
        )
        .expect("pentagon parses");
        assert_eq!(pentagon.info.triangles, 3);
        assert_eq!(pentagon.model.vertices.len(), 5);
    }

    #[test]
    fn all_four_face_reference_forms_parse() {
        let obj = "\
v 0 0 0
v 1 0 0
v 0 1 0
vt 0 0
vt 1 0
vt 0 1
vn 0 0 1
f 1 2 3
f 1/1 2/2 3/3
f 1//1 2//1 3//1
f 1/1/1 2/2/1 3/3/1
";
        let loaded = load(obj, None).expect("parses");
        assert_eq!(loaded.info.triangles, 4);
        assert!(loaded.info.had_uvs);
        assert!(loaded.info.had_normals);
        // Four different (v, vt, vn) combinations of the same three corners.
        assert_eq!(loaded.model.vertices.len(), 12);
        // `vt 1 0` is the bottom-right of an OBJ sheet and the top-right of a
        // macroquad texture, so v is flipped on the way in.
        let flipped = loaded
            .model
            .vertices
            .iter()
            .any(|v| (v.uv - vec2(1.0, 1.0)).length() < 1e-5);
        assert!(flipped, "uv v was not flipped");
    }

    #[test]
    fn negative_indices_count_back_from_the_end() {
        let obj = "\
v 9 9 9
v 0 0 0
v 1 0 0
v 0 1 0
f -3 -2 -1
";
        let loaded = load(obj, None).expect("parses");
        assert_eq!(loaded.info.triangles, 1);
        // The unused first vertex must not drag the bounds out to 9.
        assert_eq!(loaded.info.max, vec3(1.0, 1.0, 0.0));
        assert!(
            (nearest(&loaded.model, vec3(0.0, 1.0, 0.0)) - vec3(0.0, 1.0, 0.0)).length() < 1e-5
        );
    }

    #[test]
    fn kd_lands_in_the_vertex_colours_and_usemtl_switches() {
        let obj = "\
mtllib bits.mtl
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
usemtl red
f 1 2 3
usemtl blue
f 1 3 4
";
        let mtl = "\
# two materials
newmtl red
Kd 1.0 0.0 0.0
map_Kd skin.png
map_Kd skin.png
newmtl blue
Kd 0.0 0.0 1.0
d 0.5
";
        let loaded = load(obj, Some(mtl)).expect("parses");
        assert_eq!(loaded.info.triangles, 2);
        assert_eq!(loaded.info.textures, vec!["skin.png".to_string()]);
        // Two corners are shared, but the material is part of a vertex's
        // identity, so they cannot merge across the two faces.
        assert_eq!(loaded.model.vertices.len(), 6);
        for vertex in &loaded.model.vertices[..3] {
            let [r, g, b, a] = vertex.color;
            assert!(r > 0 && g == 0 && b == 0, "red face is {:?}", vertex.color);
            assert_eq!(a, 255);
        }
        for vertex in &loaded.model.vertices[3..] {
            let [r, g, b, a] = vertex.color;
            assert!(r == 0 && g == 0 && b > 0, "blue face is {:?}", vertex.color);
            // `d 0.5` is half opacity.
            assert!((i32::from(a) - 127).abs() <= 1, "alpha is {a}");
        }
    }

    #[test]
    fn a_white_kd_leaves_a_texture_at_full_brightness() {
        // The shipped models carry their colour in the PNG, so `Kd 1 1 1`
        // must survive as plain white on the lit side, not a grey tint that
        // washes the texture out.
        let obj = "\
v 0 0 0
v 1 0 0
v 0 0 1
vn 0 1 0
usemtl skin
f 1//1 2//1 3//1
";
        let mtl = "newmtl skin\nKd 1 1 1\nmap_Kd character.png\n";
        let loaded = load(obj, Some(mtl)).expect("parses");
        assert_eq!(loaded.info.textures, vec!["character.png".to_string()]);
        // Facing straight up, into the light: only the fake light touches it,
        // and it stays neutral grey-white rather than picking up a tint.
        for vertex in &loaded.model.vertices {
            let [r, g, b, a] = vertex.color;
            assert_eq!((r, g, b, a), (r, r, r, 255), "white Kd picked up a tint");
            assert!(r > 235, "lit white is {r}, the texture would look dirty");
        }
    }

    #[test]
    fn six_float_vertex_lines_keep_their_position() {
        // Kenney's exporter writes `v x y z r g b`. A parser that insists on
        // exactly three numbers rejects every model we ship.
        let obj = "\
v 0.4 0 0.2 1 1 1
v 1.4 0 0.2 1 1 1
v 0.4 2 0.2 1 1 1
vn 0 1 0
f 1//1 2//1 3//1
";
        let loaded = load(obj, None).expect("six-float vertices parse");
        assert_eq!(loaded.info.triangles, 1);
        assert_eq!(loaded.info.min, vec3(0.4, 0.0, 0.2));
        assert_eq!(loaded.info.max, vec3(1.4, 2.0, 0.2));
    }

    #[test]
    fn vertex_colours_multiply_into_the_material() {
        const PLAIN: &str = "\
v 0 0 0
v 1 0 0
v 0 0 1
vn 0 1 0
f 1//1 2//1 3//1
";
        const WHITE_TINT: &str = "\
v 0 0 0 1 1 1
v 1 0 0 1 1 1
v 0 0 1 1 1 1
vn 0 1 0
f 1//1 2//1 3//1
";
        const HALF_GREEN: &str = "\
v 0 0 0 0 0.5 0
v 1 0 0 0 0.5 0
v 0 0 1 0 0.5 0
vn 0 1 0
f 1//1 2//1 3//1
";
        let plain = load(PLAIN, None).expect("parses");
        let white = load(WHITE_TINT, None).expect("parses");
        // `1 1 1` is what our own models carry: it has to be a no-op.
        for (a, b) in plain.model.vertices.iter().zip(&white.model.vertices) {
            assert_eq!(a.color, b.color, "a white vertex colour changed the vertex");
            assert_eq!(a.position, b.position);
        }

        let green = load(HALF_GREEN, None).expect("parses");
        for vertex in &green.model.vertices {
            let [r, g, b, _] = vertex.color;
            assert_eq!((r, b), (0, 0), "vertex colour did not multiply in");
            let full = plain.model.vertices[0].color[1];
            assert!(
                (i32::from(g) - i32::from(full) / 2).abs() <= 1,
                "green is {g}, half of {full} expected"
            );
        }
    }

    #[test]
    fn file_normals_shade_the_vertices() {
        let obj = "\
v 0 0 0
v 1 0 0
v 0 1 0
vn 0 1 0
vn 0 -1 0
f 1//1 2//1 3//1
f 1//2 2//2 3//2
";
        let loaded = load(obj, None).expect("parses");
        assert_eq!(loaded.model.vertices.len(), 6);
        // The fake light comes mostly from above, so the up-facing copy of the
        // triangle has to be brighter than the down-facing one.
        let up = loaded.model.vertices[0].color[0];
        let down = loaded.model.vertices[3].color[0];
        assert!(up > down, "up {up} is not brighter than down {down}");
        // Ambient keeps the dark side off black.
        assert!(down > 100, "unlit side is {down}, too dark");
        assert!((loaded.model.vertices[3].normal.truncate() - Vec3::NEG_Y).length() < 1e-5);
    }

    #[test]
    fn a_shared_corner_is_one_vertex() {
        // Two coplanar triangles: same winding, same normal, so the two
        // corners on the shared edge are genuinely the same vertex.
        let obj = "\
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
f 1 2 3
f 1 3 4
";
        let loaded = load(obj, None).expect("parses");
        assert_eq!(loaded.info.triangles, 2);
        assert_eq!(loaded.model.indices.len(), 6);
        assert_eq!(loaded.model.vertices.len(), 4, "corners were not merged");
    }

    #[test]
    fn broken_files_are_errors_not_panics() {
        let out_of_range = load("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 4\n", None);
        assert!(
            out_of_range
                .as_ref()
                .err()
                .is_some_and(|e| e.contains("out of range")),
            "got {:?}",
            out_of_range.err()
        );
        // Negatives reaching past the start of the list are out of range too.
        assert!(load("v 0 0 0\nv 1 0 0\nv 0 1 0\nf -4 -2 -1\n", None).is_err());
        assert!(load("v 0 0 0\nv 1 0 0\n", None).is_err(), "no faces");
        assert!(load("# nothing here\n", None).is_err(), "no vertices");
        assert!(
            load("v 0 nope 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n", None)
                .err()
                .is_some_and(|e| e.contains("not a number")),
            "malformed number"
        );
        assert!(load("v 0 0\nf 1 2 3\n", None).is_err(), "short vertex");
        assert!(
            load("v 0 0 0\nv 1 0 0\nv 0 1 0\nf 1 2\n", None).is_err(),
            "a face needs three corners"
        );
    }

    #[test]
    fn too_many_vertices_is_a_clear_error() {
        use std::fmt::Write;

        // One past the u16 ceiling, every vertex unique so nothing merges.
        let mut obj = String::new();
        let faces = MAX_VERTICES / 3 + 1;
        for i in 0..faces * 3 {
            writeln!(obj, "v {i} {} 0", i % 7).unwrap();
        }
        for face in 0..faces {
            let base = face * 3 + 1;
            writeln!(obj, "f {base} {} {}", base + 1, base + 2).unwrap();
        }
        // `expect_err` would want `Loaded: Debug`, which `Model` is not.
        let error = load(&obj, None).err().expect("must refuse");
        assert!(error.contains("65536"), "unhelpful message: {error}");
        assert!(error.contains("lower-poly"), "unhelpful message: {error}");
    }

    /// Two groups sharing corners, with faces before any `g` and a group that
    /// is reopened later, so every routing rule is exercised at once.
    const GROUPED: &str = "\
mtllib bits.mtl
v 0 0 0
v 1 0 0
v 1 1 0
v 0 1 0
v 0 0 5
vt 0 0
vt 1 0
vt 1 1
vn 0 0 1
usemtl red
f 1 2 3
g left
f 1/1/1 2/2/1 3/3/1
g right
usemtl blue
f 1 3 4
g empty
g left
f 1 2 5
";

    const GROUPED_MTL: &str = "newmtl red\nKd 1 0 0\nnewmtl blue\nKd 0 0 1\n";

    #[test]
    fn groups_split_in_first_seen_order() {
        let groups = load_groups(GROUPED, Some(GROUPED_MTL)).expect("parses");
        let names: Vec<&str> = groups.iter().map(|g| g.name.as_str()).collect();
        // `empty` got no face, so it is not a group worth drawing.
        assert_eq!(names, ["default", "left", "right"]);
        let triangles: Vec<usize> = groups.iter().map(|g| g.model.triangle_count()).collect();
        assert_eq!(
            triangles,
            [1, 2, 1],
            "reopened `left` did not collect both faces"
        );
        // Each group is its own index buffer: indices never point past it.
        for group in &groups {
            let len = group.model.vertices.len() as u16;
            assert!(
                group.model.indices.iter().all(|&i| i < len),
                "{}",
                group.name
            );
        }
        // Bounds are per group: only `left` reaches the vertex at z = 5.
        assert_eq!(groups[1].min, Vec3::ZERO);
        assert_eq!(groups[1].max, vec3(1.0, 1.0, 5.0));
        assert_eq!(groups[2].max, vec3(1.0, 1.0, 0.0));
        assert_eq!(groups[2].min, Vec3::ZERO);
    }

    #[test]
    fn groups_shade_exactly_like_load() {
        let whole = load(GROUPED, Some(GROUPED_MTL)).expect("parses");
        let groups = load_groups(GROUPED, Some(GROUPED_MTL)).expect("parses");
        // Every grouped vertex must exist, bit for bit, in the unsplit model:
        // same material, same light, same flipped uv.
        let mut total = 0;
        for group in &groups {
            for vertex in &group.model.vertices {
                let found = whole.model.vertices.iter().any(|w| {
                    w.position == vertex.position
                        && w.uv == vertex.uv
                        && w.color == vertex.color
                        && w.normal == vertex.normal
                });
                assert!(found, "{} has a vertex `load` never made", group.name);
            }
            total += group.model.triangle_count();
        }
        assert_eq!(total, whole.info.triangles);
        // The textured face's uv (1, 0) arrives flipped to (1, 1).
        assert!(groups[1]
            .model
            .vertices
            .iter()
            .any(|v| (v.uv - vec2(1.0, 1.0)).length() < 1e-6));
        // `right` switched to blue before its face.
        for vertex in &groups[2].model.vertices {
            let [r, _, b, _] = vertex.color;
            assert!(r == 0 && b > 0, "right is {:?}", vertex.color);
        }
    }

    #[test]
    fn load_ignores_groups() {
        // The unsplit loader must be unchanged by `g`: one model, all faces.
        let loaded = load(GROUPED, Some(GROUPED_MTL)).expect("parses");
        assert_eq!(loaded.info.triangles, 4);
        assert_eq!(loaded.info.max, vec3(1.0, 1.0, 5.0));
    }

    #[test]
    fn groups_without_a_g_are_one_default_group() {
        let groups = load_groups(TRIANGLE.replace("g thing\n", "").as_str(), None).expect("parses");
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].name, "default");
        assert!(
            load_groups("v 0 0 0\nv 1 0 0\ng a\n", None).is_err(),
            "no faces"
        );
        assert!(load_groups("g a\n", None).is_err(), "no vertices");
    }

    #[test]
    fn normalise_centres_and_stands_the_model_on_the_floor() {
        let obj = "\
v -2 10 -2
v 2 10 -2
v 0 14 2
f 1 2 3
";
        let mut loaded = load(obj, None).expect("parses");
        normalise(&mut loaded.model, &loaded.info, 2.0, Axis::Y);
        let (min, max) = bounds(&loaded.model);
        assert!(min.y.abs() < 1e-5, "floor is at {}", min.y);
        assert!((max.y - 2.0).abs() < 1e-5, "height is {}", max.y - min.y);
        assert!((min.x + max.x).abs() < 1e-5, "x is off centre");
        assert!((min.z + max.z).abs() < 1e-5, "z is off centre");
        // Uniform scale: the source is 4 wide and 4 tall, so both halve.
        assert!((max.x - min.x - 2.0).abs() < 1e-5, "x was distorted");
    }

    #[test]
    fn normalise_rotates_a_z_up_model_without_mirroring() {
        // Asymmetric on purpose: the corner at source +Y is the only one off
        // the floor after a correct rotation, so it pins the handedness.
        let obj = "\
v 0 0 0
v 4 0 0
v 0 3 1
v 0 0 6
f 1 2 3
f 1 2 4
";
        let mut loaded = load(obj, None).expect("parses");
        assert_eq!(loaded.info.max, vec3(4.0, 3.0, 6.0));
        normalise(&mut loaded.model, &loaded.info, 6.0, Axis::Z);

        let (min, max) = bounds(&loaded.model);
        assert!(min.y.abs() < 1e-5, "floor is at {}", min.y);
        assert!((max.y - 6.0).abs() < 1e-5, "height is {}", max.y - min.y);
        assert!((min.x + max.x).abs() < 1e-5, "x is off centre");
        assert!((min.z + max.z).abs() < 1e-5, "z is off centre");
        // Source +Z is the top of the model now, not a side.
        let top = vec3(-2.0, 6.0, 1.5);
        assert!((nearest(&loaded.model, top) - top).length() < 1e-5);

        // The one vertex lifted off the floor is the image of (0, 3, 1). A
        // real rotation about X sends it to -z; the mirroring axis swap
        // (x, y, z) -> (x, z, y) would send it to +z instead.
        let lifted = loaded
            .model
            .vertices
            .iter()
            .map(|v| v.position)
            .find(|p| p.y > 0.5 && p.y < 5.0)
            .expect("the asymmetric corner survived");
        assert!(lifted.z < 0.0, "model was mirrored: corner at {lifted}");
        assert!((lifted - vec3(-2.0, 1.0, -1.5)).length() < 1e-5, "{lifted}");
    }
}
