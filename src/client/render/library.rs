//! Loading the art: textures, characters, weapons, pickups and props.
//!
//! Everything is read at run time from `assets/` so art can land or change
//! without a rebuild, and anything missing or unreadable falls back to the
//! generated art in [`crate::assets`] or a built-in shape. A broken file never
//! stops the game from starting; it only looks plainer.

use std::collections::HashMap;

use macroquad::file::{load_file, load_string};
use macroquad::miniquad::{FilterMode as MqFilter, MipmapFilterMode, TextureWrap};
use macroquad::prelude::*;

use crate::assets::Assets;
use crate::game::{Theme, Weapon, PLAYER_HEIGHT};
use crate::mesh3d::{self, Model};
use crate::obj;
use crate::rig::HumanoidRig;

use super::optics::{self, OpticModel};

/// Index into [`Library::textures`]. 0 is "no texture" (plain vertex colour).
pub type TexId = usize;
pub const UNTEXTURED: TexId = 0;

/// A model and the texture it samples.
pub struct Mdl {
    pub model: Model,
    pub tex: TexId,
    /// Middle and extent of the raw bounds, so it can be centred and sized
    /// without walking its vertices every frame.
    pub center: Vec3,
    pub size: Vec3,
}

impl Mdl {
    pub fn new(model: Model, tex: TexId) -> Mdl {
        let (lo, hi) = model.bounds();
        Mdl {
            model,
            tex,
            center: (lo + hi) * 0.5,
            size: hi - lo,
        }
    }
}

pub struct Skin {
    pub rig: HumanoidRig,
    pub tex: TexId,
}

pub struct Library {
    /// Slot 0 is None (untextured); every other slot a loaded texture.
    pub textures: Vec<Option<Texture2D>>,
    by_path: HashMap<String, TexId>,
    /// Index = skin number; 0 (the eyeball) is always None.
    pub skins: Vec<Option<Skin>>,
    pub eye: Mdl,
    /// Indexed by `Weapon::index()`.
    pub weapons: Vec<Mdl>,
    /// The sights the guns carry, indexed by `optics::index`: bodies drawn
    /// untextured, glass on the effects sheet.
    pub optics: [OpticModel; 3],
    pub projectile: Mdl,
    pub health: Mdl,
    pub armor: Mdl,
    pub ammo: Mdl,
    /// Prop models by kind name, for this map's theme.
    pub props: HashMap<String, Mdl>,
    pub wall: TexId,
    pub floor: TexId,
    pub ceiling: TexId,
    /// The effects sprite sheet (see [`atlas`]).
    pub atlas: TexId,
}

/// Where the assets folder is: next to the working directory when the game
/// is started from its folder, else the source tree it was built from.
pub fn asset_path(relative: &str) -> String {
    let local = std::path::Path::new("assets").join(relative);
    if local.exists() {
        return local.to_string_lossy().into_owned();
    }
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("assets")
        .join(relative)
        .to_string_lossy()
        .into_owned()
}

/// The character file letter for a skin number: 1..=18 are a..r. 0 is the
/// eyeball (no file). Anything past 18 wraps round rather than failing, so a
/// newer client's skin still shows as somebody.
pub fn skin_letter(skin: u8) -> Option<char> {
    if skin == 0 {
        return None;
    }
    let count = crate::client::settings::CHARACTER_SKINS;
    let index = (skin - 1) % count;
    Some((b'a' + index) as char)
}

/// The character model file for a skin number, relative to `assets/`.
pub fn skin_file(skin: u8) -> Option<String> {
    skin_letter(skin).map(|letter| format!("models/characters/character-{letter}.obj"))
}

/// Props that exist for a theme, by file name.
#[cfg(test)]
pub fn theme_props(theme: Theme) -> &'static [&'static str] {
    match theme {
        Theme::Facility => &["barrel", "tank", "crate", "terminal", "generator", "pipe"],
        Theme::Dungeon => &["barrel", "crate", "pillar", "rubble", "brazier", "lantern"],
        Theme::Neon => &["pylon", "pillar", "cube", "antenna", "beacon"],
        Theme::Classic => &[],
    }
}

/// Folder for a theme's textures and props. Classic borrows the facility's
/// props: its look is the generated stone, but a map can still dress it.
fn theme_dir(theme: Theme) -> &'static str {
    match theme {
        Theme::Dungeon => "dungeon",
        Theme::Neon => "neon",
        Theme::Facility | Theme::Classic => "facility",
    }
}

impl Library {
    pub async fn load(theme: Theme, prop_kinds: &[String]) -> Library {
        let generated = Assets::load().await;
        let mut lib = Library {
            textures: vec![None],
            by_path: HashMap::new(),
            skins: Vec::new(),
            eye: Mdl::new(mesh3d::sphere_model(14, 22), UNTEXTURED),
            weapons: Vec::new(),
            optics: optics::ALL.map(|optic| optics::build(optic, solid_texel())),
            projectile: Mdl::new(Model::new(), UNTEXTURED),
            health: Mdl::new(Model::new(), UNTEXTURED),
            armor: Mdl::new(Model::new(), UNTEXTURED),
            ammo: Mdl::new(Model::new(), UNTEXTURED),
            props: HashMap::new(),
            wall: UNTEXTURED,
            floor: UNTEXTURED,
            ceiling: UNTEXTURED,
            atlas: UNTEXTURED,
        };

        // Surfaces: the theme's files, else the generated stone.
        let (wall, floor, ceiling) = if theme == Theme::Classic {
            (None, None, None)
        } else {
            let dir = format!("textures/{}", theme_dir(theme));
            (
                lib.texture(&format!("{dir}/wall.png"), Look::Surface).await,
                lib.texture(&format!("{dir}/floor.png"), Look::Surface)
                    .await,
                lib.texture(&format!("{dir}/ceiling.png"), Look::Surface)
                    .await,
            )
        };
        lib.wall = wall.unwrap_or_else(|| lib.adopt(generated.wall.clone(), Look::Surface));
        lib.floor = floor.unwrap_or_else(|| lib.adopt(generated.floor.clone(), Look::Surface));
        lib.ceiling =
            ceiling.unwrap_or_else(|| lib.adopt(generated.ceiling.clone(), Look::Surface));
        lib.eye.tex = lib.adopt(generated.eye_sphere.clone(), Look::Smooth);

        let sheet = atlas();
        lib.atlas = lib.adopt(
            Texture2D::from_rgba8(ATLAS as u16, ATLAS as u16, &sheet),
            Look::Smooth,
        );

        // Characters. A skin that fails to load shows as the eyeball.
        lib.skins.push(None);
        for skin in 1..=crate::client::settings::CHARACTER_SKINS {
            let loaded = match skin_file(skin) {
                Some(file) => lib.skin(&file).await,
                None => None,
            };
            lib.skins.push(loaded);
        }

        for weapon in crate::game::weapons::ALL_WEAPONS {
            let loaded = lib.model("models/weapons", weapon.code()).await;
            let mdl = loaded.unwrap_or_else(|| fallback_weapon(weapon));
            lib.weapons.push(mdl);
        }
        for optic in optics::ALL {
            if let Some(loaded) = optic_file(optic).await {
                lib.optics[optics::index(optic)] = loaded;
            }
        }
        lib.projectile = lib
            .model("models/weapons", "rocket-projectile")
            .await
            .unwrap_or_else(|| {
                let model = mesh3d::box_model(vec3(0.1, 0.24, 0.1), Color::new(0.9, 0.5, 0.2, 1.0));
                Mdl::new(model, UNTEXTURED)
            });
        let placeholder =
            |color: Color| Mdl::new(mesh3d::box_model(vec3(0.3, 0.3, 0.3), color), UNTEXTURED);
        lib.health = lib
            .model("models/pickups", "health")
            .await
            .unwrap_or_else(|| placeholder(Color::new(0.9, 0.2, 0.2, 1.0)));
        lib.armor = lib
            .model("models/pickups", "armor")
            .await
            .unwrap_or_else(|| placeholder(Color::new(0.9, 0.8, 0.2, 1.0)));
        lib.ammo = lib
            .model("models/pickups", "ammo")
            .await
            .unwrap_or_else(|| placeholder(Color::new(0.5, 0.6, 0.4, 1.0)));

        // Props: the theme's own folder first, then any other theme's, so a
        // hand-made map may borrow a barrel from next door.
        for kind in prop_kinds {
            if lib.props.contains_key(kind) {
                continue;
            }
            let mut found = None;
            for dir in [theme_dir(theme), "facility", "dungeon", "neon"] {
                if let Some(mdl) = lib.model(&format!("models/props/{dir}"), kind).await {
                    found = Some(mdl);
                    break;
                }
            }
            if let Some(mdl) = found {
                lib.props.insert(kind.clone(), mdl);
            }
        }
        lib
    }

    pub fn texture_of(&self, id: TexId) -> Option<Texture2D> {
        self.textures.get(id).cloned().flatten()
    }

    fn adopt(&mut self, texture: Texture2D, look: Look) -> TexId {
        look.apply(&texture);
        self.textures.push(Some(texture));
        self.textures.len() - 1
    }

    /// Load a PNG once; later requests for the same file share it.
    async fn texture(&mut self, relative: &str, look: Look) -> Option<TexId> {
        if let Some(&id) = self.by_path.get(relative) {
            return Some(id);
        }
        let bytes = load_file(&asset_path(relative)).await.ok()?;
        let image = Image::from_file_with_format(&bytes, Some(ImageFormat::Png)).ok()?;
        let id = self.adopt(Texture2D::from_image(&image), look);
        self.by_path.insert(relative.to_string(), id);
        Some(id)
    }

    /// `dir/name.obj` with its MTL and texture. None if it will not load.
    async fn model(&mut self, dir: &str, name: &str) -> Option<Mdl> {
        let text = load_string(&asset_path(&format!("{dir}/{name}.obj")))
            .await
            .ok()?;
        let mtl = load_string(&asset_path(&format!("{dir}/{name}.mtl")))
            .await
            .ok();
        let loaded = obj::load(&text, mtl.as_deref()).ok()?;
        // No map_Kd means the colour is all in the vertices and the UVs may
        // be junk (the Space Kit props): draw it untextured.
        let tex = match loaded.info.textures.first() {
            Some(file) => self
                .texture(&format!("{dir}/{file}"), Look::Palette)
                .await
                .unwrap_or(UNTEXTURED),
            None => UNTEXTURED,
        };
        Some(Mdl::new(loaded.model, tex))
    }

    async fn skin(&mut self, relative: &str) -> Option<Skin> {
        let text = load_string(&asset_path(relative)).await.ok()?;
        let mtl_path = relative.replace(".obj", ".mtl");
        let mtl = load_string(&asset_path(&mtl_path)).await.ok();
        let groups = obj::load_groups(&text, mtl.as_deref()).ok()?;
        let rig = HumanoidRig::from_groups(groups, PLAYER_HEIGHT, true).ok()?;
        let dir = relative.rsplit_once('/').map_or("", |(dir, _)| dir);
        let file = mtl.as_deref().and_then(map_kd)?;
        let tex = self
            .texture(&format!("{dir}/{file}"), Look::Palette)
            .await?;
        Some(Skin { rig, tex })
    }
}

/// An optic from `assets/models/optics/`, or None to keep the built-in one.
async fn optic_file(optic: optics::Optic) -> Option<OpticModel> {
    let (name, _) = optics::asset(optic);
    let text = load_string(&asset_path(&format!("models/optics/{name}.obj")))
        .await
        .ok()?;
    let mtl = load_string(&asset_path(&format!("models/optics/{name}.mtl")))
        .await
        .ok();
    let groups = obj::load_groups(&text, mtl.as_deref()).ok()?;
    optics::from_groups(optic, groups, solid_texel())
}

/// A UV in the middle of the effects sheet's solid white cell, for flat
/// see-through surfaces drawn with the soft pass.
fn solid_texel() -> Vec2 {
    let uv = Sprite::Solid.uv();
    vec2((uv.u0 + uv.u1) * 0.5, (uv.v0 + uv.v1) * 0.5)
}

/// The first `map_Kd` file an MTL names.
pub fn map_kd(mtl: &str) -> Option<String> {
    mtl.lines().find_map(|line| {
        let line = line.trim();
        line.strip_prefix("map_Kd")
            .map(|rest| rest.trim().to_string())
            .filter(|file| !file.is_empty())
    })
}

/// A stand-in for a weapon model that will not load: the generated gun,
/// stretched to the real model's bounds so the viewmodel layout still fits.
fn fallback_weapon(weapon: Weapon) -> Mdl {
    let mut model = mesh3d::gun_model();
    let (lo, hi) = model.bounds();
    let l = super::viewmodel::layout(weapon);
    let size = (hi - lo).max(Vec3::splat(1e-4));
    let scale = (l.max - l.min) / size;
    for v in &mut model.vertices {
        v.position = l.min + (v.position - lo) * scale;
    }
    Mdl::new(model, UNTEXTURED)
}

/// How a texture is sampled.
#[derive(Clone, Copy)]
enum Look {
    /// Tiled surfaces: repeat, smooth, mipmapped so far floors do not shimmer.
    Surface,
    /// Kenney colour palettes and pixel skins: nearest, or neighbouring
    /// swatches bleed into each other. Repeat, because the character UVs run
    /// past 1 and rely on wrapping.
    Palette,
    /// Sprites and the eyeball: smooth, clamped.
    Smooth,
}

impl Look {
    fn apply(self, texture: &Texture2D) {
        let id = texture.raw_miniquad_id();
        // Safe: only reached with a live graphics context, from `load`.
        let gl = unsafe { get_internal_gl() };
        let ctx = gl.quad_context;
        match self {
            Look::Surface => {
                ctx.texture_set_wrap(id, TextureWrap::Repeat, TextureWrap::Repeat);
                ctx.texture_set_filter(id, MqFilter::Linear, MipmapFilterMode::None);
                ctx.texture_generate_mipmaps(id);
                ctx.texture_set_min_filter(id, MqFilter::Linear, MipmapFilterMode::Linear);
            }
            Look::Palette => {
                ctx.texture_set_wrap(id, TextureWrap::Repeat, TextureWrap::Repeat);
                ctx.texture_set_filter(id, MqFilter::Nearest, MipmapFilterMode::None);
            }
            Look::Smooth => {
                ctx.texture_set_wrap(id, TextureWrap::Clamp, TextureWrap::Clamp);
                ctx.texture_set_filter(id, MqFilter::Linear, MipmapFilterMode::None);
            }
        }
    }
}

// ------------------------------------------------------------------ atlas

/// Side of the square effects sprite sheet, in texels.
pub const ATLAS: usize = 256;

use super::batch::Rect4;

/// Named cells of the sheet. The effect sprites are white with their shape
/// in alpha, to be tinted; the decals carry their own colours.
#[derive(Clone, Copy, Debug)]
pub enum Sprite {
    /// A soft round glow.
    Dot,
    /// A lumpy smoke puff.
    Smoke,
    /// A thin soft ring: shockwaves and pickup bases.
    Ring,
    /// A four-pointed star: muzzle flashes.
    Flare,
    /// Soft across u, flat along v: the cross-section of a beam or line.
    Beam,
    /// Solid white: hard-edged shapes and tinted overlays.
    Solid,
    /// A bullet hole: dark core, lighter chipped rim, faint soot.
    Hole,
    /// A blast mark: dark, blotchy, with streaks thrown outward.
    Scorch,
}

impl Sprite {
    /// The UV rectangle, inset half a texel so filtering never reaches the
    /// neighbouring cell.
    pub fn uv(self) -> Rect4 {
        let (x, y, size) = match self {
            Sprite::Dot => (0, 0, 64),
            Sprite::Smoke => (64, 0, 64),
            Sprite::Ring => (0, 64, 64),
            Sprite::Flare => (64, 64, 32),
            Sprite::Beam => (96, 64, 32),
            Sprite::Solid => (64, 96, 32),
            Sprite::Hole => (128, 0, 64),
            Sprite::Scorch => (192, 0, 64),
        };
        let texel = 1.0 / ATLAS as f32;
        Rect4 {
            u0: (x as f32 + 0.5) * texel,
            v0: (y as f32 + 0.5) * texel,
            u1: ((x + size) as f32 - 0.5) * texel,
            v1: ((y + size) as f32 - 0.5) * texel,
        }
    }
}

/// Paint the sheet: RGBA8, `ATLAS` x `ATLAS`. Pure, so it can be tested.
pub fn atlas() -> Vec<u8> {
    let mut px = vec![0u8; ATLAS * ATLAS * 4];
    let byte = |x: f32| (x.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
    let mut put = |x: usize, y: usize, a: f32| {
        let i = (y * ATLAS + x) * 4;
        px[i..i + 4].copy_from_slice(&[255, 255, 255, byte(a)]);
    };
    // Cell-local coordinates in -1..1.
    let cell = |x0: usize,
                y0: usize,
                size: usize,
                f: &dyn Fn(f32, f32) -> f32,
                put: &mut dyn FnMut(usize, usize, f32)| {
        for y in 0..size {
            for x in 0..size {
                let u = (x as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                let v = (y as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                put(x0 + x, y0 + y, f(u, v));
            }
        }
    };
    let edge = |r: f32| 1.0 - smoothstep(0.82, 1.0, r);
    cell(
        0,
        0,
        64,
        &|u, v| {
            let r = (u * u + v * v).sqrt();
            (-r * r * 4.5).exp() * edge(r)
        },
        &mut put,
    );
    cell(
        64,
        0,
        64,
        &|u, v| {
            let r = (u * u + v * v).sqrt();
            let n = value_noise(u * 3.0 + 7.0, v * 3.0 + 3.0) * 0.6
                + value_noise(u * 7.0, v * 7.0 + 11.0) * 0.4;
            ((1.0 - r).max(0.0).powf(1.3) * (0.45 + 0.75 * n)) * edge(r)
        },
        &mut put,
    );
    cell(
        0,
        64,
        64,
        &|u, v| {
            let r = (u * u + v * v).sqrt();
            let d = (r - 0.78) / 0.09;
            (-d * d).exp() * edge(r) + (-r * r * 6.0).exp() * 0.08
        },
        &mut put,
    );
    cell(
        64,
        64,
        32,
        &|u, v| {
            let r = (u * u + v * v).sqrt();
            let core = (-r * r * 14.0).exp();
            let streak =
                |a: f32, b: f32| (-(b * b) * 400.0).exp() * (1.0 - a.abs()).max(0.0).powf(1.5);
            (core + streak(u, v) + streak(v, u) * 0.7).min(1.0) * edge(r.min(1.0) * 0.9)
        },
        &mut put,
    );
    cell(
        96,
        64,
        32,
        &|u, _| (-u * u * 5.0).exp() * (1.0 - smoothstep(0.85, 1.0, u.abs())),
        &mut put,
    );
    cell(64, 96, 32, &|_, _| 1.0, &mut put);

    // Decals: colour and alpha both painted.
    let mut paint = |x0: usize, y0: usize, size: usize, f: &dyn Fn(f32, f32) -> ([f32; 3], f32)| {
        for y in 0..size {
            for x in 0..size {
                let u = (x as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                let v = (y as f32 + 0.5) / size as f32 * 2.0 - 1.0;
                let (rgb, a) = f(u, v);
                let i = ((y0 + y) * ATLAS + x0 + x) * 4;
                px[i..i + 4].copy_from_slice(&[byte(rgb[0]), byte(rgb[1]), byte(rgb[2]), byte(a)]);
            }
        }
    };
    paint(128, 0, 64, &hole);
    paint(192, 0, 64, &scorch);
    px
}

/// Layer `top` over `bottom` (straight alpha).
fn over(top: ([f32; 3], f32), bottom: ([f32; 3], f32)) -> ([f32; 3], f32) {
    let a = top.1 + bottom.1 * (1.0 - top.1);
    if a <= 1e-5 {
        return ([0.0; 3], 0.0);
    }
    let mix = |t: f32, b: f32| (t * top.1 + b * bottom.1 * (1.0 - top.1)) / a;
    (
        [
            mix(top.0[0], bottom.0[0]),
            mix(top.0[1], bottom.0[1]),
            mix(top.0[2], bottom.0[2]),
        ],
        a,
    )
}

/// A bullet hole, in cell coordinates -1..1: soot, a chipped light rim of
/// broken surface, and the dark hole itself. The edges wobble with the angle
/// so no two sides of it are the same.
fn hole(u: f32, v: f32) -> ([f32; 3], f32) {
    let r = (u * u + v * v).sqrt();
    let (s, c) = v.atan2(u).sin_cos();
    let rim_edge = 0.52 + 0.22 * value_noise(c * 2.2 + 11.0, s * 2.2 + 2.0);
    let core_edge = 0.3 + 0.08 * value_noise(c * 1.7 + 5.0, s * 1.7 + 5.0);
    let grain = value_noise(u * 9.0 + 3.0, v * 9.0 + 1.0);
    let soot = ([0.07, 0.065, 0.06], 0.4 * (1.0 - smoothstep(0.25, 0.98, r)));
    let rim = (
        [
            0.42 + 0.14 * grain,
            0.41 + 0.14 * grain,
            0.39 + 0.14 * grain,
        ],
        0.55 * (1.0 - smoothstep(rim_edge - 0.12, rim_edge, r)),
    );
    let core = (
        [0.025, 0.022, 0.02],
        1.0 - smoothstep(core_edge - 0.07, core_edge, r),
    );
    over(core, over(rim, soot))
}

/// A blast mark: darkest at the middle, blotchy, with streaks of soot
/// thrown out along random rays.
fn scorch(u: f32, v: f32) -> ([f32; 3], f32) {
    let r = (u * u + v * v).sqrt();
    let (s, c) = v.atan2(u).sin_cos();
    let blotch = value_noise(u * 3.5 + 9.0, v * 3.5 + 4.0) * 0.6
        + value_noise(u * 8.0, v * 8.0 + 13.0) * 0.4;
    let rays = smoothstep(0.5, 0.85, value_noise(c * 5.0 + 3.0, s * 5.0 + 7.0));
    let body = (1.0 - r).max(0.0).powf(0.9) * 1.25 * (0.65 + 0.35 * blotch);
    let streak = rays * (1.0 - r).max(0.0) * 0.55;
    let a = ((body + streak) * (1.0 - smoothstep(0.82, 1.0, r))).min(0.93);
    let warm = smoothstep(0.2, 0.9, r);
    (
        [
            0.03 + 0.04 * warm,
            0.027 + 0.025 * warm,
            0.024 + 0.012 * warm,
        ],
        a,
    )
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Smooth value noise in 0..1, hashed from the lattice.
fn value_noise(x: f32, y: f32) -> f32 {
    let hash = |i: i32, j: i32| {
        let mut h = (i as u32).wrapping_mul(374_761_393) ^ (j as u32).wrapping_mul(668_265_263);
        h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
        (h ^ (h >> 16)) as f32 / u32::MAX as f32
    };
    let (i, j) = (x.floor() as i32, y.floor() as i32);
    let (fx, fy) = (x - x.floor(), y - y.floor());
    let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
    let top = hash(i, j) + (hash(i + 1, j) - hash(i, j)) * sx;
    let bottom = hash(i, j + 1) + (hash(i + 1, j + 1) - hash(i, j + 1)) * sx;
    top + (bottom - top) * sy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn skins_map_to_character_files() {
        assert_eq!(skin_file(0), None, "skin 0 is the eyeball");
        assert_eq!(
            skin_file(1).as_deref(),
            Some("models/characters/character-a.obj")
        );
        assert_eq!(
            skin_file(18).as_deref(),
            Some("models/characters/character-r.obj")
        );
        // Out of range wraps instead of failing.
        assert_eq!(skin_letter(19), Some('a'));
        assert_eq!(skin_letter(255), skin_letter(((255 - 1) % 18) + 1));
        // Every selectable skin has its file on disk.
        for skin in 1..=crate::client::settings::CHARACTER_SKINS {
            let file = skin_file(skin).unwrap();
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("assets")
                .join(&file);
            assert!(path.exists(), "{file} is missing");
        }
    }

    #[test]
    fn mtl_texture_names_are_found() {
        let mtl = "# x\nnewmtl texture-a\nKd 1 1 1\nmap_Kd texture-a.png\n";
        assert_eq!(map_kd(mtl).as_deref(), Some("texture-a.png"));
        assert_eq!(map_kd("newmtl a\nKd 1 0 0\n"), None);
    }

    #[test]
    fn the_atlas_cells_do_not_overlap_and_stay_on_the_sheet() {
        let sprites = [
            Sprite::Dot,
            Sprite::Smoke,
            Sprite::Ring,
            Sprite::Flare,
            Sprite::Beam,
            Sprite::Solid,
            Sprite::Hole,
            Sprite::Scorch,
        ];
        for (i, a) in sprites.iter().enumerate() {
            let ra = a.uv();
            assert!(ra.u0 > 0.0 && ra.v0 > 0.0 && ra.u1 < 1.0 && ra.v1 < 1.0);
            for b in &sprites[i + 1..] {
                let rb = b.uv();
                let apart = ra.u1 <= rb.u0 || rb.u1 <= ra.u0 || ra.v1 <= rb.v0 || rb.v1 <= ra.v0;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
        let px = atlas();
        assert_eq!(px.len(), ATLAS * ATLAS * 4);
        // The dot is bright in the middle and gone at the corner.
        let alpha = |x: usize, y: usize| px[(y * ATLAS + x) * 4 + 3];
        assert!(alpha(32, 32) > 240 && alpha(1, 1) < 5);
        // Decals have a see-through background and a dark heart.
        for (x, y) in [(128, 0), (192, 0)] {
            assert!(alpha(x + 1, y + 1) < 5, "decal corner is not clear");
            let i = ((y + 32) * ATLAS + x + 32) * 4;
            assert!(px[i + 3] > 200 && px[i] < 40, "decal centre is not dark");
        }
    }

    #[test]
    fn every_theme_prop_file_exists() {
        for theme in [Theme::Facility, Theme::Dungeon, Theme::Neon] {
            for prop in theme_props(theme) {
                let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("assets/models/props")
                    .join(theme_dir(theme))
                    .join(format!("{prop}.obj"));
                assert!(path.exists(), "{}", path.display());
            }
        }
    }
}
