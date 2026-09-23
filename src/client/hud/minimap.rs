//! Top-left radar: the whole maze, north up, with players, pickups and rockets.
//!
//! The walls are baked once per map into a small texture (8 texels a cell)
//! and drawn as a single quad, so the map costs the same whatever its size.
//! Only the handful of dots on top are drawn per frame.

use std::cell::RefCell;

use macroquad::prelude::*;

use super::style::*;
use crate::client::settings::Settings;
use crate::client::state::ClientState;
use crate::game::Team;
use crate::maze::Maze;

const CELL_TEXELS: usize = 8;

struct Baked {
    fingerprint: u64,
    texture: Texture2D,
}

#[derive(Default)]
pub struct Minimap {
    // `Hud::draw` takes `&self`; the bake happens on first use of each map.
    baked: RefCell<Option<Baked>>,
}

/// Cheap identity for a maze: FNV over its size and walls. A few thousand
/// cells hash in microseconds, far less than rebuilding the texture.
fn fingerprint(maze: &Maze) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |v: u64| {
        h ^= v;
        h = h.wrapping_mul(0x0100_0000_01b3);
    };
    feed(maze.width as u64);
    feed(maze.height as u64);
    for y in 0..maze.height as i32 {
        let mut row = 0u64;
        for x in 0..maze.width as i32 {
            row = row.rotate_left(1) ^ maze.is_wall(x, y) as u64;
        }
        feed(row);
    }
    h
}

fn bake(maze: &Maze) -> Texture2D {
    let (w, h) = (maze.width * CELL_TEXELS, maze.height * CELL_TEXELS);
    let mut bytes = vec![0u8; w * h * 4];
    let floor = [255u8, 255, 255, 14];
    let wall = [70u8, 86, 108, 235];
    let edge = [150u8, 190, 230, 255];
    for py in 0..h {
        for px in 0..w {
            let (cx, cy) = ((px / CELL_TEXELS) as i32, (py / CELL_TEXELS) as i32);
            let (lx, ly) = (px % CELL_TEXELS, py % CELL_TEXELS);
            let rgba = if !maze.is_wall(cx, cy) {
                floor
            } else {
                // A bright rim on wall faces that border open floor, so the
                // corridors read as outlined passages rather than blobs.
                let last = CELL_TEXELS - 1;
                let rim = (lx == 0 && !maze.is_wall(cx - 1, cy))
                    || (lx == last && !maze.is_wall(cx + 1, cy))
                    || (ly == 0 && !maze.is_wall(cx, cy - 1))
                    || (ly == last && !maze.is_wall(cx, cy + 1));
                if rim {
                    edge
                } else {
                    wall
                }
            };
            let i = (py * w + px) * 4;
            bytes[i..i + 4].copy_from_slice(&rgba);
        }
    }
    let texture = Texture2D::from_rgba8(w as u16, h as u16, &bytes);
    texture.set_filter(FilterMode::Linear);
    texture
}

impl Minimap {
    pub fn draw(&self, ui: &Ui, state: &ClientState, settings: &Settings) {
        let maze = &state.map.maze;
        if maze.width == 0 || maze.height == 0 {
            return;
        }
        let print = fingerprint(maze);
        let mut baked = self.baked.borrow_mut();
        if baked.as_ref().map(|b| b.fingerprint) != Some(print) {
            *baked = Some(Baked {
                fingerprint: print,
                texture: bake(maze),
            });
        }
        let Some(baked) = baked.as_ref() else { return };

        let size = ui.px(200.0).min(ui.sh * 0.3).round();
        let pad = ui.px(6.0).round();
        let (x0, y0) = (ui.margin, ui.margin);
        let inner = size - pad * 2.0;
        let cell = inner / maze.width.max(maze.height) as f32;
        let (mw, mh) = (cell * maze.width as f32, cell * maze.height as f32);
        let (w, h) = (mw + pad * 2.0, mh + pad * 2.0);
        panel(x0, y0, w, h, 1.0);
        let (ox, oy) = (x0 + pad, y0 + pad);
        draw_texture_ex(
            &baked.texture,
            ox,
            oy,
            WHITE,
            DrawTextureParams {
                dest_size: Some(vec2(mw, mh)),
                ..Default::default()
            },
        );
        let to_screen = |x: f32, y: f32| vec2(ox + x * cell, oy + y * cell);

        // Pickups that are there to be taken.
        let icon = (cell * 0.55).clamp(ui.px(4.0), ui.px(9.0));
        for (spot, _) in state
            .map
            .pickups
            .iter()
            .zip(&state.pickups)
            .filter(|(_, &up)| up)
        {
            let (px, py) = spot.position();
            let p = to_screen(px, py);
            icon_pickup(spot.kind, p.x, p.y, icon, 1.0);
        }

        let my_team = state.my_snap.as_ref().map(|s| s.team).unwrap_or(Team::None);
        let teams = state.mode.has_teams();
        let dot = (cell * 0.32).clamp(ui.px(2.5), ui.px(4.5));
        for r in state.remotes.iter().filter(|r| r.snap.alive()) {
            let color = if teams { team_color(r.snap.team) } else { DANGER };
            let p = to_screen(r.x, r.y);
            draw_circle(p.x, p.y, dot + 1.0, alpha(SHADOW, 0.9));
            draw_circle(p.x, p.y, dot, color);
            if teams && r.snap.team == my_team && my_team != Team::None {
                // Friends get a light ring so they read apart from enemies at a glance.
                draw_circle_lines(p.x, p.y, dot + ui.px(1.5), 1.0, alpha(INK, 0.7));
            }
        }

        for rocket in &state.rockets {
            let p = to_screen(rocket.pos.x, rocket.pos.z);
            draw_circle(p.x, p.y, ui.px(1.8), ROCKET_DOT);
        }

        if state.me.alive {
            let me = to_screen(state.me.x, state.me.y);
            let yaw = state.me.yaw;
            // View cone: the real horizontal field of view, narrowed while
            // aiming down the sights.
            let aspect = ui.sw / ui.sh.max(1.0);
            let fov = state.me.zoomed_fov(settings.fov.to_radians());
            let half_h = ((fov * 0.5).tan() * aspect).atan();
            let reach = cell * 4.5;
            const SEGMENTS: usize = 6;
            let cone = alpha(ACCENT, 0.16);
            for i in 0..SEGMENTS {
                let a0 = yaw - half_h + 2.0 * half_h * i as f32 / SEGMENTS as f32;
                let a1 = yaw - half_h + 2.0 * half_h * (i + 1) as f32 / SEGMENTS as f32;
                draw_triangle(
                    me,
                    me + vec2(a0.cos(), a0.sin()) * reach,
                    me + vec2(a1.cos(), a1.sin()) * reach,
                    cone,
                );
            }
            let s = (cell * 0.75).clamp(ui.px(5.0), ui.px(9.0));
            let fwd = vec2(yaw.cos(), yaw.sin());
            let side = vec2(-fwd.y, fwd.x);
            let tip = me + fwd * s;
            let left = me - fwd * s * 0.6 + side * s * 0.62;
            let right = me - fwd * s * 0.6 - side * s * 0.62;
            let back = me - fwd * s * 0.25;
            let outline = alpha(SHADOW, 0.9);
            let grow = |p: Vec2| me + (p - me) * 1.3;
            draw_triangle(grow(tip), grow(left), grow(right), outline);
            draw_triangle(tip, left, back, ACCENT);
            draw_triangle(tip, back, right, ACCENT);
        }
    }
}
