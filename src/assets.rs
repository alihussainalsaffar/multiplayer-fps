//! Art and sound, all of it made by us.
//!
//! The textures are painted pixel by pixel at start-up instead of being
//! shipped as image files: there is no decoder to pull in, no extra crate,
//! and nothing whose licence anyone has to check. The four WAV files under
//! `assets/` are the one exception, and they come out of the committed
//! `assets/make_sounds.py`, so they are ours too.
//!
//! Every generator is seeded with a fixed xorshift, so the game looks
//! identical on every machine and on every run.

use macroquad::audio::{load_sound_from_bytes, Sound};
use macroquad::prelude::*;

pub const TEX_SIZE: u32 = 64;
/// The eyeball is stretched a long way when a player is close, so it is
/// drawn at more than wall resolution.
pub const EYE_SIZE: u32 = 128;
pub const GUN_W: u32 = 192;
pub const GUN_H: u32 = 128;

/// How much darker an east/west wall face is. The renderer picks `wall_side`
/// for those faces instead of shading per pixel.
const SIDE_SHADE: f32 = 0.65;

/// Supersampling factor for the two sprites. The walls stay aliased on
/// purpose (nearest filtering, retro look); the sprites must not.
const SS: u32 = 3;

// Shared palette entries, kept as floats because every generator shades them
// before writing bytes.
const OUTLINE: [f32; 3] = [18.0, 18.0, 23.0];
const SCLERA: [f32; 3] = [247.0, 245.0, 238.0];
const IRIS: [f32; 3] = [46.0, 104.0, 200.0];
const PUPIL: [f32; 3] = [10.0, 10.0, 14.0];

pub struct Assets {
    pub wall: Texture2D,
    pub wall_side: Texture2D,
    pub floor: Texture2D,
    pub eye: Texture2D,
    pub gun: Texture2D,
    pub shoot: Option<Sound>,
    pub hit: Option<Sound>,
    pub death: Option<Sound>,
    pub step: Option<Sound>,
}

impl Assets {
    /// Never fails: audio that cannot be decoded simply stays `None` so the
    /// game still runs on a machine without a sound device.
    pub async fn load() -> Assets {
        let face = wall_image();
        let wall = Texture2D::from_image(&face);
        let wall_side = Texture2D::from_image(&darkened(&face, SIDE_SHADE));
        let floor = Texture2D::from_image(&floor_image());
        // Nearest keeps the raycaster crisp; a blurred stripe looks like mud.
        wall.set_filter(FilterMode::Nearest);
        wall_side.set_filter(FilterMode::Nearest);
        floor.set_filter(FilterMode::Nearest);

        // The sprites are scaled smoothly, so they keep the default filter.
        let eye = Texture2D::from_image(&eye_image());
        let gun = Texture2D::from_image(&gun_image());

        Assets {
            wall,
            wall_side,
            floor,
            eye,
            gun,
            shoot: sound(include_bytes!("../assets/shoot.wav")).await,
            hit: sound(include_bytes!("../assets/hit.wav")).await,
            death: sound(include_bytes!("../assets/death.wav")).await,
            step: sound(include_bytes!("../assets/step.wav")).await,
        }
    }
}

/// A decode failure is not worth killing the game over: play on in silence.
async fn sound(bytes: &[u8]) -> Option<Sound> {
    load_sound_from_bytes(bytes).await.ok()
}

// ---------------------------------------------------------------- plumbing

/// Deterministic xorshift, the same one `maze.rs` uses, so the generated art
/// is byte for byte identical everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }

    /// A float in `0.0..1.0`, taken from the high bits which mix best.
    fn unit(&mut self) -> f32 {
        (self.next() >> 40) as f32 / 16_777_216.0
    }
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn mix3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    [mix(a[0], b[0], t), mix(a[1], b[1], t), mix(a[2], b[2], t)]
}

fn scale3(c: [f32; 3], s: f32) -> [f32; 3] {
    [c[0] * s, c[1] * s, c[2] * s]
}

fn unit3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    [v[0] / len, v[1] / len, v[2] / len]
}

fn byte(v: f32) -> u8 {
    v.clamp(0.0, 255.0) as u8
}

fn blank(width: u32, height: u32) -> Image {
    Image::gen_image_color(width as u16, height as u16, Color::new(0.0, 0.0, 0.0, 0.0))
}

fn put(image: &mut Image, x: u32, y: u32, rgba: [u8; 4]) {
    let at = ((y * image.width as u32 + x) * 4) as usize;
    image.bytes[at..at + 4].copy_from_slice(&rgba);
}

/// Tileable value noise over a `TEX_SIZE` square: a random lattice sampled
/// with wrapping bilinear interpolation, so the left edge always agrees with
/// the right one. `lattice == TEX_SIZE` degenerates into plain white noise,
/// which is what the fine grain layer wants.
fn value_noise(rng: &mut Rng, lattice: usize) -> Vec<f32> {
    let size = TEX_SIZE as usize;
    let points: Vec<f32> = (0..lattice * lattice).map(|_| rng.unit()).collect();
    let scale = size as f32 / lattice as f32;
    let mut out = vec![0.0f32; size * size];

    for y in 0..size {
        let fy = y as f32 / scale;
        let (y0, ty) = (fy as usize % lattice, smooth(fy - fy.floor()));
        let y1 = (y0 + 1) % lattice;
        for x in 0..size {
            let fx = x as f32 / scale;
            let (x0, tx) = (fx as usize % lattice, smooth(fx - fx.floor()));
            let x1 = (x0 + 1) % lattice;
            let top = mix(points[y0 * lattice + x0], points[y0 * lattice + x1], tx);
            let bottom = mix(points[y1 * lattice + x0], points[y1 * lattice + x1], tx);
            out[y * size + x] = mix(top, bottom, ty);
        }
    }
    out
}

/// Smoothstep: linear interpolation alone leaves visible lattice creases.
fn smooth(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Box-filter an `SS`-times oversampled buffer down to its final size. RGB is
/// averaged weighted by alpha, otherwise the transparent border bleeds a dark
/// fringe into the silhouette.
fn downsample(samples: &[[f32; 4]], width: u32, height: u32) -> Image {
    let mut image = blank(width, height);
    let taken = (SS * SS) as f32;

    for y in 0..height {
        for x in 0..width {
            let (mut r, mut g, mut b, mut a) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            for sy in 0..SS {
                for sx in 0..SS {
                    let at = ((y * SS + sy) * width * SS + x * SS + sx) as usize;
                    let s = samples[at];
                    r += s[0] * s[3];
                    g += s[1] * s[3];
                    b += s[2] * s[3];
                    a += s[3];
                }
            }
            let rgba = if a > 0.0 {
                [byte(r / a), byte(g / a), byte(b / a), byte(a / taken * 255.0)]
            } else {
                [0, 0, 0, 0]
            };
            put(&mut image, x, y, rgba);
        }
    }
    image
}

// ------------------------------------------------------------------- walls

const COURSE_H: u32 = 16;
const BRICK_W: u32 = 32;
const MORTAR: u32 = 2;
/// Slides the vertical joints away from x = 0 so the tile seam falls in the
/// middle of a brick face instead of splitting a mortar line in two.
const JOINT_SHIFT: u32 = 8;
const BRICKS: usize = (TEX_SIZE / COURSE_H * 2) as usize;

const BRICK_BASE: [f32; 3] = [152.0, 146.0, 136.0];
const MORTAR_BASE: [f32; 3] = [86.0, 84.0, 80.0];

/// Staggered stone courses. Both the brick grid and the noise have periods
/// that divide 64, which is what makes the result tile.
fn wall_image() -> Image {
    let size = TEX_SIZE;
    let mut rng = Rng(0xA5F1_C0DE_1234_5678);
    // Three octaves: broad damp patches, stone-sized mottling, fine grit.
    let blotches = value_noise(&mut rng, 8);
    let stones = value_noise(&mut rng, 32);
    let grain = value_noise(&mut rng, size as usize);

    // One tint per brick, so no two neighbours look stamped from one mould.
    // Mostly a brightness offset shared by all three channels: jittering them
    // independently turns a stone wall into a patchwork quilt.
    let mut tints = [[0.0f32; 3]; BRICKS];
    for tint in tints.iter_mut() {
        let level = (rng.unit() * 2.0 - 1.0) * 21.0;
        for channel in tint.iter_mut() {
            *channel = level + (rng.unit() * 2.0 - 1.0) * 3.5;
        }
    }

    let mut image = blank(size, size);
    for y in 0..size {
        let course = y / COURSE_H;
        let bv = y % COURSE_H;
        let stagger = (course % 2) * (BRICK_W / 2);
        for x in 0..size {
            let u = (x + JOINT_SHIFT + stagger) % size;
            let bu = u % BRICK_W;
            let at = (y * size + x) as usize;
            let n = 0.50 * blotches[at] + 0.36 * stones[at] + 0.14 * grain[at];

            let rgba = if bu < MORTAR || bv < MORTAR {
                // Mortar is flatter than stone, so it varies less.
                shaded(MORTAR_BASE, [0.0; 3], 0.84 + 0.30 * n)
            } else {
                let mut shade = 0.80 + 0.42 * n;
                if bv == MORTAR || bu == MORTAR {
                    shade *= 1.10; // lit top and left edges
                }
                if bv == COURSE_H - 1 {
                    shade *= 0.80; // the face sits proud, so it casts downwards
                }
                if bu == BRICK_W - 1 {
                    shade *= 0.88;
                }
                shaded(BRICK_BASE, tints[(course * 2) as usize + (u / BRICK_W) as usize], shade)
            };
            put(&mut image, x, y, rgba);
        }
    }
    image
}

fn shaded(base: [f32; 3], tint: [f32; 3], shade: f32) -> [u8; 4] {
    [
        byte((base[0] + tint[0]) * shade),
        byte((base[1] + tint[1]) * shade),
        byte((base[2] + tint[2]) * shade),
        255,
    ]
}

/// Every channel scaled by `factor`, alpha untouched.
fn darkened(image: &Image, factor: f32) -> Image {
    let mut out = blank(image.width as u32, image.height as u32);
    for (dst, src) in out.bytes.chunks_exact_mut(4).zip(image.bytes.chunks_exact(4)) {
        dst[0] = byte(src[0] as f32 * factor);
        dst[1] = byte(src[1] as f32 * factor);
        dst[2] = byte(src[2] as f32 * factor);
        dst[3] = src[3];
    }
    out
}

const SLAB: u32 = 32;
const SLAB_SHIFT: u32 = 12;
const FLOOR_BASE: [f32; 3] = [60.0, 59.0, 57.0];

/// Worn flagstones: much darker and much flatter than the walls, because the
/// floor is only ever seen at a glancing angle and must not draw the eye.
fn floor_image() -> Image {
    let size = TEX_SIZE;
    let mut rng = Rng(0x51A3_7E02_9C4B_11D7);
    let blotches = value_noise(&mut rng, 4);
    let stones = value_noise(&mut rng, 16);
    let grain = value_noise(&mut rng, size as usize);

    let mut image = blank(size, size);
    for y in 0..size {
        let jv = (y + SLAB_SHIFT) % SLAB;
        for x in 0..size {
            let ju = (x + SLAB_SHIFT) % SLAB;
            let at = (y * size + x) as usize;
            let n = 0.46 * blotches[at] + 0.38 * stones[at] + 0.16 * grain[at];

            let mut shade = 0.78 + 0.40 * n;
            if grain[at] > 0.94 {
                shade *= 1.30; // sparse bright grit
            }
            if ju == 0 || jv == 0 {
                shade *= 0.55; // the joint between two slabs
            }
            put(&mut image, x, y, shaded(FLOOR_BASE, [0.0; 3], shade));
        }
    }
    image
}

// ----------------------------------------------------------------- eyeball

/// The Maze Wars eye: a shaded white sphere with a blue iris staring straight
/// down the barrel. Kept neutral apart from the iris because the renderer
/// tints the whole sprite to tell players apart.
fn eye_image() -> Image {
    let size = EYE_SIZE;
    let hi = size * SS;
    let mut samples = vec![[0.0f32; 4]; (hi * hi) as usize];

    let centre = size as f32 / 2.0;
    let r_edge = size as f32 * 0.470;
    let r_ball = size as f32 * 0.442;
    let r_iris = size as f32 * 0.180;
    let r_pupil = size as f32 * 0.082;
    let r_spec = size as f32 * 0.038;
    let spec = (size as f32 * -0.078, size as f32 * -0.088);
    // Key light from the upper left, the direction the rest of the HUD implies.
    let light = unit3([-0.45, -0.55, 0.70]);

    for iy in 0..hi {
        let py = (iy as f32 + 0.5) / SS as f32 - centre;
        for ix in 0..hi {
            let px = (ix as f32 + 0.5) / SS as f32 - centre;
            let d = (px * px + py * py).sqrt();
            if d > r_edge {
                continue; // outside the sprite, stays fully transparent
            }

            // Default is the dark keyline that makes the eye readable against
            // a brightly lit wall.
            let mut colour = OUTLINE;
            if d <= r_ball {
                // Treat the disc as a sphere so the sclera has real volume.
                let (nx, ny) = (px / r_ball, py / r_ball);
                let nz = (1.0 - (nx * nx + ny * ny)).max(0.0).sqrt();
                let lambert = (nx * light[0] + ny * light[1] + nz * light[2]).max(0.0);
                let shade = (0.62 + 0.40 * lambert) * (0.84 + 0.16 * nz.sqrt());

                colour = scale3(SCLERA, shade);
                if d < r_iris {
                    let t = d / r_iris;
                    // Faint radial fibres, otherwise the iris is a flat sticker.
                    let fibre = 1.0 + 0.10 * (py.atan2(px) * 13.0).sin();
                    let mut depth = 0.78 + 0.34 * t;
                    if t > 0.86 {
                        depth *= 0.52; // dark limbal ring
                    }
                    colour = scale3(IRIS, shade * depth * fibre);
                }
                if d < r_pupil {
                    colour = scale3(PUPIL, 0.55 + 0.45 * shade);
                }
                // Highlight goes on last so it also catches the pupil.
                let sd = ((px - spec.0).powi(2) + (py - spec.1).powi(2)).sqrt();
                if sd < r_spec {
                    let k = (1.0 - sd / r_spec).powf(0.6) * 0.95;
                    colour = mix3(colour, [255.0, 255.0, 255.0], k);
                }
                // Blend into the keyline instead of butting against it.
                if d > r_ball - 2.0 {
                    colour = mix3(colour, OUTLINE, (d - (r_ball - 2.0)) / 2.0 * 0.85);
                }
            }
            samples[(iy * hi + ix) as usize] = [colour[0], colour[1], colour[2], 1.0];
        }
    }
    downsample(&samples, size, size)
}

// --------------------------------------------------------------- viewmodel

/// A rotated local frame. Parts are written as plain boxes along an axis,
/// which is what lets the whole weapon be tilted without doing trigonometry
/// part by part.
struct Frame {
    ox: f32,
    oy: f32,
    ax: f32,
    ay: f32,
}

impl Frame {
    fn new(ox: f32, oy: f32, ax: f32, ay: f32) -> Frame {
        let len = (ax * ax + ay * ay).sqrt();
        Frame { ox, oy, ax: ax / len, ay: ay / len }
    }

    /// `(along the axis, across it)` for a point in image space.
    fn local(&self, x: f32, y: f32) -> (f32, f32) {
        let (px, py) = (x - self.ox, y - self.oy);
        (px * self.ax + py * self.ay, py * self.ax - px * self.ay)
    }
}

struct Part {
    frame: usize,
    u0: f32,
    u1: f32,
    v0: f32,
    v1: f32,
    colour: [f32; 3],
    /// Energy parts ignore the key light; they are their own source.
    glow: bool,
}

const GUN_BODY: [f32; 3] = [132.0, 138.0, 148.0];
const GUN_TRIM: [f32; 3] = [92.0, 97.0, 106.0];
const GUN_BARREL: [f32; 3] = [66.0, 70.0, 78.0];
const GUN_GRIP: [f32; 3] = [78.0, 68.0, 60.0];
const GUN_RIDGE: [f32; 3] = [48.0, 42.0, 38.0];
const GUN_GLOW: [f32; 3] = [72.0, 214.0, 232.0];
const OUTLINE_W: f32 = 2.0;

/// First-person blaster, anchored just below the bottom edge near the centre
/// and raking up and to the left, the way a held weapon recedes on screen.
fn gun_image() -> Image {
    let (hi_w, hi_h) = (GUN_W * SS, GUN_H * SS);
    let mut samples = vec![[0.0f32; 4]; (hi_w * hi_h) as usize];

    // Anchored just past the bottom edge, right of centre, raking up and to
    // the left. The elevation is shallow enough to leave the grip on screen.
    let muzzle = Frame::new(GUN_W as f32 * 0.62, GUN_H as f32 * 0.97, -0.52, -0.854);
    // The grip hangs off the underside and rakes back, so it emerges from
    // below the receiver instead of hiding behind it.
    let gx = muzzle.ox + muzzle.ax * 22.0 + muzzle.ay * 10.0;
    let gy = muzzle.oy + muzzle.ay * 22.0 - muzzle.ax * 10.0;
    let frames = [muzzle, Frame::new(gx, gy, 0.30, 0.954)];

    // With the weapon raking up and to the left, +v is the side facing the
    // upper right: that is the top, where the rail and the sight belong, and
    // -v is the underside that carries the cell.
    // Back to front: the grip is behind the body, the glow details on top.
    let parts = [
        Part { frame: 1, u0: -10.0, u1: 60.0, v0: -15.0, v1: 15.0, colour: GUN_GRIP, glow: false },
        Part { frame: 1, u0: 8.0, u1: 12.0, v0: -15.0, v1: 15.0, colour: GUN_RIDGE, glow: false },
        Part { frame: 1, u0: 18.0, u1: 22.0, v0: -15.0, v1: 15.0, colour: GUN_RIDGE, glow: false },
        Part { frame: 1, u0: 28.0, u1: 32.0, v0: -15.0, v1: 15.0, colour: GUN_RIDGE, glow: false },
        Part { frame: 0, u0: 26.0, u1: 84.0, v0: -19.0, v1: 19.0, colour: GUN_BODY, glow: false },
        Part { frame: 0, u0: 44.0, u1: 78.0, v0: 18.0, v1: 25.0, colour: GUN_TRIM, glow: false },
        Part { frame: 0, u0: 72.0, u1: 78.0, v0: 24.0, v1: 31.0, colour: GUN_TRIM, glow: false },
        Part { frame: 0, u0: 38.0, u1: 58.0, v0: -27.0, v1: -18.0, colour: GUN_GLOW, glow: true },
        Part { frame: 0, u0: 80.0, u1: 120.0, v0: -10.0, v1: 10.0, colour: GUN_BARREL, glow: false },
        Part { frame: 0, u0: 86.0, u1: 91.0, v0: -15.0, v1: 15.0, colour: GUN_BODY, glow: false },
        Part { frame: 0, u0: 96.0, u1: 101.0, v0: -15.0, v1: 15.0, colour: GUN_BODY, glow: false },
        Part { frame: 0, u0: 106.0, u1: 111.0, v0: -15.0, v1: 15.0, colour: GUN_BODY, glow: false },
        Part { frame: 0, u0: 118.0, u1: 128.0, v0: -14.0, v1: 14.0, colour: GUN_TRIM, glow: false },
        Part { frame: 0, u0: 40.0, u1: 78.0, v0: -4.0, v1: 0.0, colour: GUN_GLOW, glow: true },
        Part { frame: 0, u0: 121.0, u1: 129.0, v0: -7.0, v1: 7.0, colour: GUN_GLOW, glow: true },
    ];

    for iy in 0..hi_h {
        let py = (iy as f32 + 0.5) / SS as f32;
        for ix in 0..hi_w {
            let px = (ix as f32 + 0.5) / SS as f32;
            let mut colour: Option<[f32; 3]> = None;

            // Pass one: the silhouette grown by a couple of pixels, giving
            // every part a dark keyline against a bright wall.
            for part in &parts {
                let (u, v) = frames[part.frame].local(px, py);
                if u >= part.u0 - OUTLINE_W
                    && u <= part.u1 + OUTLINE_W
                    && v >= part.v0 - OUTLINE_W
                    && v <= part.v1 + OUTLINE_W
                {
                    colour = Some(OUTLINE);
                    break;
                }
            }
            // Pass two: the parts themselves, later ones covering earlier.
            for part in &parts {
                let (u, v) = frames[part.frame].local(px, py);
                if u >= part.u0 && u <= part.u1 && v >= part.v0 && v <= part.v1 {
                    colour = Some(shade_part(part, u, v));
                }
            }

            if let Some(c) = colour {
                samples[(iy * hi_w + ix) as usize] = [c[0], c[1], c[2], 1.0];
            }
        }
    }
    downsample(&samples, GUN_W, GUN_H)
}

fn shade_part(part: &Part, u: f32, v: f32) -> [f32; 3] {
    let half = (part.v1 - part.v0) / 2.0;
    let t = (v - (part.v0 + part.v1) / 2.0) / half;
    if part.glow {
        return scale3(part.colour, 0.88 + 0.26 * (1.0 - t * t));
    }
    // A cylindrical highlight pushed toward the lit side turns a flat box
    // into something that reads as round metal.
    let k = (t + 0.35) / 0.50;
    let lit = 0.64 + 0.58 * (-(k * k)).exp();
    let along = 1.0 - 0.12 * ((u - part.u0) / (part.u1 - part.u0));
    let bevel = if t.abs() > 0.86 { 0.76 } else { 1.0 };
    scale3(part.colour, lit * along * bevel)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The read counterpart of `put`; only the assertions ever need it.
    fn texel(image: &Image, x: u32, y: u32) -> [u8; 4] {
        let at = ((y * image.width as u32 + x) * 4) as usize;
        [
            image.bytes[at],
            image.bytes[at + 1],
            image.bytes[at + 2],
            image.bytes[at + 3],
        ]
    }

    /// Mean absolute channel difference between two columns of an image.
    fn column_gap(image: &Image, left: u32, right: u32) -> f32 {
        let height = image.height as u32;
        let mut total = 0.0;
        for y in 0..height {
            let (a, b) = (texel(image, left, y), texel(image, right, y));
            for channel in 0..3 {
                total += (a[channel] as f32 - b[channel] as f32).abs();
            }
        }
        total / (height * 3) as f32
    }

    #[test]
    fn images_have_the_expected_size() {
        let wall = wall_image();
        assert_eq!((wall.width as u32, wall.height as u32), (TEX_SIZE, TEX_SIZE));
        let floor = floor_image();
        assert_eq!((floor.width as u32, floor.height as u32), (TEX_SIZE, TEX_SIZE));
        let eye = eye_image();
        assert_eq!((eye.width as u32, eye.height as u32), (EYE_SIZE, EYE_SIZE));
        let gun = gun_image();
        assert_eq!((gun.width as u32, gun.height as u32), (GUN_W, GUN_H));
        assert_eq!(wall.bytes.len(), (TEX_SIZE * TEX_SIZE * 4) as usize);
    }

    #[test]
    fn wall_tiles_seamlessly() {
        let wall = wall_image();
        let seam = column_gap(&wall, TEX_SIZE - 1, 0);
        // The seam must be no worse than an ordinary pair of neighbours; if
        // the brick grid did not wrap, a mortar line would land here and the
        // gap would jump into the dozens.
        let neighbours = column_gap(&wall, 20, 21);
        assert!(seam < 12.0, "seam gap {seam}");
        assert!(seam < neighbours + 8.0, "seam {seam} vs neighbours {neighbours}");

        // No pixel across the seam may jump by a whole shade step either.
        for y in 0..TEX_SIZE {
            let (a, b) = (texel(&wall, TEX_SIZE - 1, y), texel(&wall, 0, y));
            for channel in 0..3 {
                let jump = (a[channel] as i32 - b[channel] as i32).abs();
                assert!(jump < 45, "row {y} channel {channel} jumps {jump}");
            }
        }
    }

    #[test]
    fn wall_side_is_uniformly_darker() {
        let wall = wall_image();
        let side = darkened(&wall, SIDE_SHADE);
        let mut bright = 0.0f32;
        let mut dim = 0.0f32;
        for (dark, lit) in side.bytes.chunks_exact(4).zip(wall.bytes.chunks_exact(4)) {
            assert_eq!(dark[3], lit[3], "alpha must survive the darkening");
            for channel in 0..3 {
                assert!(dark[channel] <= lit[channel]);
                // Every wall pixel is well lit, so the drop must be real.
                assert!(dark[channel] < lit[channel]);
                bright += lit[channel] as f32;
                dim += dark[channel] as f32;
            }
        }
        let ratio = dim / bright;
        assert!((ratio - SIDE_SHADE).abs() < 0.02, "ratio {ratio}");
    }

    #[test]
    fn eye_is_a_disc_on_a_transparent_field() {
        let eye = eye_image();
        let last = EYE_SIZE - 1;
        for (x, y) in [(0, 0), (last, 0), (0, last), (last, last)] {
            assert_eq!(texel(&eye, x, y)[3], 0, "corner {x},{y} must be clear");
        }
        let middle = EYE_SIZE / 2;
        assert_eq!(texel(&eye, middle, middle)[3], 255);
        // Middle of the pupil: nearly black, which is what makes it read.
        assert!(texel(&eye, middle, middle)[0] < 40);
        // A band of sclera well outside the iris must be bright and neutral.
        let white = texel(&eye, middle, middle - (EYE_SIZE as f32 * 0.33) as u32);
        assert_eq!(white[3], 255);
        assert!(white[0] > 150, "sclera too dark: {white:?}");
        assert!(white[0].abs_diff(white[2]) < 30, "sclera not neutral: {white:?}");
    }

    #[test]
    fn gun_is_drawn_and_clears_the_corners() {
        let gun = gun_image();
        let (right, bottom) = (GUN_W - 1, GUN_H - 1);
        for (x, y) in [(0, 0), (right, 0), (0, bottom), (right, bottom)] {
            assert_eq!(texel(&gun, x, y)[3], 0, "corner {x},{y} must be clear");
        }
        let opaque = gun
            .bytes
            .chunks_exact(4)
            .filter(|texel| texel[3] > 200)
            .count();
        let coverage = opaque as f32 / (GUN_W * GUN_H) as f32;
        assert!(
            (0.10..0.60).contains(&coverage),
            "the weapon covers {coverage} of the sprite"
        );
    }

    #[test]
    fn generation_is_deterministic() {
        // A second run on the same machine, and any run on another one, must
        // produce the same art: the generators only use the fixed xorshift.
        assert_eq!(wall_image().bytes, wall_image().bytes);
        assert_eq!(floor_image().bytes, floor_image().bytes);
        assert_eq!(eye_image().bytes, eye_image().bytes);
        assert_eq!(gun_image().bytes, gun_image().bytes);
    }

}
