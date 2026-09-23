//! The three materials the renderer draws with.
//!
//! * `lit`: the world. Baked vertex shading x texture, plus a soft headlamp
//!   around the camera, up to [`MAX_LIGHTS`] short-lived point lights
//!   (muzzle flashes, explosions, torches) and distance fog. A vertex whose
//!   `normal.w` is 1 is emissive: it ignores the lights and cuts through fog.
//! * `soft`: alpha-blended, depth-tested but not written: smoke and decals.
//! * `glow`: additive, likewise: fire, sparks, tracers, beams, neon.
//!
//! GLSL 100, the same dialect macroquad's own shaders use, so it compiles
//! wherever macroquad's does. If a driver still refuses it the renderer
//! falls back to the default pipeline: no fog or lights, but a picture.

use macroquad::miniquad::{
    BlendFactor, BlendState, BlendValue, Comparison, Equation, PipelineParams, ShaderSource,
    UniformDesc, UniformType,
};
use macroquad::prelude::*;

pub const MAX_LIGHTS: usize = 8;

const LIT_VERTEX: &str = r#"#version 100
attribute vec3 position;
attribute vec2 texcoord;
attribute vec4 color0;
attribute vec4 normal;

varying lowp vec4 color;
varying mediump vec2 uv;
varying highp vec3 world;
varying mediump vec4 nrm;

uniform mat4 Model;
uniform mat4 Projection;

void main() {
    vec4 w = Model * vec4(position, 1.0);
    world = w.xyz;
    nrm = normal;
    color = color0 / 255.0;
    uv = texcoord;
    gl_Position = Projection * w;
}
"#;

const LIT_FRAGMENT: &str = r#"#version 100
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif

varying lowp vec4 color;
varying mediump vec2 uv;
varying highp vec3 world;
varying mediump vec4 nrm;

uniform sampler2D Texture;
uniform vec4 CameraPos;
uniform vec4 FogColor;
uniform vec4 FogParams;
uniform vec4 Headlamp;
uniform vec4 LightPos[8];
uniform vec4 LightColor[8];

void main() {
    vec4 base = color * texture2D(Texture, uv);
    vec3 n = nrm.xyz;
    float hasNormal = step(0.0001, dot(n, n));
    n = n * inversesqrt(max(dot(n, n), 0.0001));

    vec3 toCam = CameraPos.xyz - world;
    float camDist = length(toCam);

    // Ambient, then a soft lamp carried by the viewer: near faces read
    // clearly, grazing ones fall away, which is most of the depth cue.
    vec3 light = vec3(FogParams.w);
    float h = clamp(1.0 - camDist / Headlamp.w, 0.0, 1.0);
    float facing = mix(1.0, 0.45 + 0.55 * max(dot(n, toCam / max(camDist, 0.001)), 0.0), hasNormal);
    light += Headlamp.rgb * h * h * facing;

    for (int i = 0; i < 8; i++) {
        vec3 d = LightPos[i].xyz - world;
        float dist = length(d);
        float att = clamp(1.0 - dist / max(LightPos[i].w, 0.001), 0.0, 1.0);
        att *= att;
        float lambert = mix(1.0, 0.25 + 0.75 * max(dot(n, d / max(dist, 0.001)), 0.0), hasNormal);
        light += LightColor[i].rgb * att * lambert;
    }

    float emissive = step(0.5, nrm.w);
    vec3 rgb = mix(base.rgb * light, base.rgb, emissive);
    float fog = smoothstep(FogParams.x, FogParams.y, camDist) * FogParams.z;
    fog *= 1.0 - 0.7 * emissive;
    gl_FragColor = vec4(mix(rgb, FogColor.rgb, fog), base.a);
}
"#;

const SOFT_FRAGMENT: &str = r#"#version 100
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif

varying lowp vec4 color;
varying mediump vec2 uv;
varying highp vec3 world;
varying mediump vec4 nrm;

uniform sampler2D Texture;
uniform vec4 CameraPos;
uniform vec4 FogColor;
uniform vec4 FogParams;

void main() {
    vec4 c = color * texture2D(Texture, uv);
    float fog = smoothstep(FogParams.x, FogParams.y, length(CameraPos.xyz - world)) * FogParams.z;
    gl_FragColor = vec4(mix(c.rgb, FogColor.rgb, fog), c.a * (1.0 - 0.5 * fog));
}
"#;

const GLOW_FRAGMENT: &str = r#"#version 100
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif

varying lowp vec4 color;
varying mediump vec2 uv;
varying highp vec3 world;
varying mediump vec4 nrm;

uniform sampler2D Texture;
uniform vec4 CameraPos;
uniform vec4 FogParams;

void main() {
    vec4 c = color * texture2D(Texture, uv);
    float fog = smoothstep(FogParams.x, FogParams.y, length(CameraPos.xyz - world)) * FogParams.z;
    // Additive: alpha is intensity, and fog swallows light rather than
    // tinting it.
    gl_FragColor = vec4(c.rgb * c.a * (1.0 - 0.85 * fog), 0.0);
}
"#;

/// What the world looks like this frame, shared by all three materials.
#[derive(Clone, Copy, Debug)]
pub struct Atmosphere {
    pub camera: Vec3,
    pub fog_color: Vec3,
    pub fog_start: f32,
    pub fog_end: f32,
    /// How opaque the fog gets at `fog_end`, 0..1.
    pub fog_max: f32,
    pub ambient: f32,
    pub headlamp: Vec3,
    pub headlamp_radius: f32,
}

/// A point light as the shader takes it.
#[derive(Clone, Copy, Debug, Default)]
pub struct PointLight {
    pub pos: Vec3,
    pub radius: f32,
    pub color: Vec3,
}

pub struct Materials {
    lit: Material,
    soft: Material,
    glow: Material,
}

impl Materials {
    /// None when the driver will not build them; the caller then draws with
    /// the default pipeline.
    pub fn load() -> Option<Materials> {
        // miniquad 0.4 turns the depth test on only for pipelines that also
        // write depth, so all three are built writing. The soft and glow
        // passes must test without writing (or sprites would clip each
        // other), so the renderer masks depth writes off around them: see
        // `Materials::begin_translucent`.
        let depth = |blend: BlendState| PipelineParams {
            depth_test: Comparison::LessOrEqual,
            depth_write: true,
            color_blend: Some(blend),
            ..Default::default()
        };
        let alpha = BlendState::new(
            Equation::Add,
            BlendFactor::Value(BlendValue::SourceAlpha),
            BlendFactor::OneMinusValue(BlendValue::SourceAlpha),
        );
        let additive = BlendState::new(Equation::Add, BlendFactor::One, BlendFactor::One);
        let shared = || {
            vec![
                UniformDesc::new("CameraPos", UniformType::Float4),
                UniformDesc::new("FogColor", UniformType::Float4),
                UniformDesc::new("FogParams", UniformType::Float4),
            ]
        };
        let mut lit_uniforms = shared();
        lit_uniforms.push(UniformDesc::new("Headlamp", UniformType::Float4));
        lit_uniforms.push(UniformDesc::new("LightPos", UniformType::Float4).array(MAX_LIGHTS));
        lit_uniforms.push(UniformDesc::new("LightColor", UniformType::Float4).array(MAX_LIGHTS));

        let make = |fragment: &str, pipeline: PipelineParams, uniforms: Vec<UniformDesc>| {
            load_material(
                ShaderSource::Glsl {
                    vertex: LIT_VERTEX,
                    fragment,
                },
                MaterialParams {
                    pipeline_params: pipeline,
                    uniforms,
                    textures: Vec::new(),
                },
            )
        };
        let built = (|| {
            Ok::<_, macroquad::Error>(Materials {
                lit: make(LIT_FRAGMENT, depth(alpha), lit_uniforms)?,
                soft: make(SOFT_FRAGMENT, depth(alpha), shared())?,
                glow: make(GLOW_FRAGMENT, depth(additive), shared())?,
            })
        })();
        match built {
            Ok(materials) => Some(materials),
            Err(error) => {
                eprintln!("renderer: lighting shader unavailable, drawing unlit ({error:?})");
                None
            }
        }
    }

    fn shared(material: &Material, air: &Atmosphere) {
        material.set_uniform("CameraPos", air.camera.extend(1.0));
        material.set_uniform("FogColor", air.fog_color.extend(1.0));
        material.set_uniform(
            "FogParams",
            vec4(air.fog_start, air.fog_end, air.fog_max, air.ambient),
        );
    }

    /// Switch to the world material with this frame's fog and lights.
    pub fn use_lit(&self, air: &Atmosphere, lights: &[PointLight]) {
        let mut pos = [Vec4::ZERO; MAX_LIGHTS];
        let mut color = [Vec4::ZERO; MAX_LIGHTS];
        for (i, light) in lights.iter().take(MAX_LIGHTS).enumerate() {
            pos[i] = light.pos.extend(light.radius);
            color[i] = light.color.extend(1.0);
        }
        Self::shared(&self.lit, air);
        self.lit
            .set_uniform("Headlamp", air.headlamp.extend(air.headlamp_radius));
        self.lit.set_uniform_array("LightPos", &pos[..]);
        self.lit.set_uniform_array("LightColor", &color[..]);
        gl_use_material(&self.lit);
    }

    /// Everything queued so far (the solid pass) is drawn now, and depth
    /// writes are masked off for what follows: translucent sprites test
    /// against the world but never hide each other. Must be paired with
    /// [`Materials::end_translucent`] before the frame's depth clear, which
    /// a masked depth buffer would silently skip.
    pub fn begin_translucent(&self) {
        // Safe: the renderer runs on the main thread with a live context,
        // and miniquad keeps no cached depth-mask state to fall out of step.
        unsafe {
            get_internal_gl().flush();
            macroquad::miniquad::gl::glDepthMask(macroquad::miniquad::gl::GL_FALSE as u8);
        }
    }

    pub fn end_translucent(&self) {
        unsafe {
            get_internal_gl().flush();
            macroquad::miniquad::gl::glDepthMask(macroquad::miniquad::gl::GL_TRUE as u8);
        }
    }

    pub fn use_soft(&self, air: &Atmosphere) {
        Self::shared(&self.soft, air);
        gl_use_material(&self.soft);
    }

    pub fn use_glow(&self, air: &Atmosphere) {
        Self::shared(&self.glow, air);
        gl_use_material(&self.glow);
    }
}
