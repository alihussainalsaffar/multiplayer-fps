//! Small status readouts: the grenade counter beside the ammo panel, the
//! stance figure beside the health panel, and the optional net graph.

use macroquad::prelude::*;

use super::model::*;
use super::style::*;
use super::Hud;
use crate::client::state::ClientState;
use crate::game::{Gait, Stance};

/// Design-pixel sizes shared with the panels they sit beside.
pub(super) const BOTTOM_PANEL_H: f32 = 72.0;
pub(super) const AMMO_PANEL_W: f32 = 236.0;
pub(super) const VITALS_PANEL_W: f32 = 262.0;
const GRENADE_PANEL_W: f32 = 64.0;
const STANCE_SLOT_W: f32 = 34.0;
const SIDE_GAP: f32 = 6.0;
const FLASH_LIFE: f32 = 0.55;
/// How far below the crosshair the mount prompt sits, design pixels.
const MOUNT_PROMPT_DROP: f32 = 58.0;

pub(super) const NET_W: f32 = 228.0;
pub(super) const NET_H: f32 = 98.0;

impl Hud {
    /// Under the crosshair: "[Mouse 4] MOUNT" while aimed at an edge a gun
    /// could brace on, and a small "MOUNTED" tag with a bracket on the
    /// bracing side once it is. Both fade in and out.
    pub(super) fn draw_mount(&self, ui: &Ui, state: &ClientState) {
        let me = &state.me;
        let (prompt_now, tag_now) = self.mount_fade.get();
        let ease = |v: f32, on: bool| {
            let step = 0.12;
            if on { (v + step).min(1.0) } else { (v - step).max(0.0) }
        };
        let prompt = ease(prompt_now, me.can_mount && me.mounted.is_none());
        let tag = ease(tag_now, me.mounted.is_some());
        self.mount_fade.set((prompt, tag));
        let y = ui.cy + ui.px(MOUNT_PROMPT_DROP);

        if prompt > 0.0 {
            let key = self.mount_key.as_str();
            let label = "MOUNT";
            let kw = self.fonts.measure(ui, key, Size::Tiny, Face::Hud) + ui.px(10.0);
            let lw = self.fonts.measure(ui, label, Size::Tiny, Face::Hud);
            let gap = ui.px(7.0);
            let kh = ui.px(16.0);
            let x = ui.cx - (kw + gap + lw) * 0.5;
            draw_rectangle(x, y - kh * 0.5, kw, kh, alpha(Color::new(0.0, 0.0, 0.0, 1.0), 0.45 * prompt));
            draw_rectangle_lines(x, y - kh * 0.5, kw, kh, ui.px(1.2), alpha(INK, 0.8 * prompt));
            self.fonts.text_at(ui, key, x + kw * 0.5, y + ui.px(4.0), Size::Tiny, Face::Hud, alpha(INK, prompt), Align::Center);
            self.fonts.text(ui, label, x + kw + gap, y + ui.px(4.0), Size::Tiny, Face::Hud, alpha(ACCENT, prompt));
        }
        if tag > 0.0 {
            let label = "MOUNTED";
            self.fonts.text_at(ui, label, ui.cx, y + ui.px(4.0), Size::Tiny, Face::Hud, alpha(GOOD, 0.9 * tag), Align::Center);
            // A bracket on the side the gun rests on, like a wall edge.
            let side = match me.mounted {
                Some(crate::game::mount::MountSide::Left) => -1.0,
                _ => 1.0,
            };
            let bx = ui.cx + side * ui.px(34.0);
            let (top, bottom) = (ui.cy - ui.px(18.0), ui.cy + ui.px(18.0));
            let t = ui.px(2.0);
            let c = alpha(GOOD, 0.75 * tag);
            draw_line(bx, top, bx, bottom, t, c);
            draw_line(bx, top, bx - side * ui.px(6.0), top, t, c);
            draw_line(bx, bottom, bx - side * ui.px(6.0), bottom, t, c);
        }
    }

    pub(super) fn draw_grenades(&self, ui: &Ui, state: &ClientState) {
        let count = state.me.grenades;
        // Remember the count to flash on a change; the first frame only notes it.
        let (seen, mut changed_at, mut rose) = self.grenade_seen.get();
        if seen != count {
            if seen != u8::MAX {
                changed_at = state.time;
                rose = count > seen;
            }
            self.grenade_seen.set((count, changed_at, rose));
        }
        let flash = (1.0 - (state.time - changed_at) / FLASH_LIFE).clamp(0.0, 1.0);

        let h = ui.px(BOTTOM_PANEL_H);
        let w = ui.px(GRENADE_PANEL_W);
        let x = ui.sw - ui.margin - ui.px(AMMO_PANEL_W) - ui.px(SIDE_GAP) - w;
        let y = ui.sh - ui.margin - h;
        panel(x, y, w, h, 1.0);
        let empty = count == 0;
        let hue = if rose { GOOD } else { WARN };
        if flash > 0.0 {
            draw_rectangle(x, y, w, h, alpha(hue, 0.22 * flash));
            draw_rectangle_lines(x, y, w, h, ui.px(1.5), alpha(hue, flash));
        }

        // Key cap, top left, where the other panels put their label.
        let key = self.throw_key.as_str();
        let kw = self.fonts.measure(ui, key, Size::Tiny, Face::Hud).max(ui.px(7.0)) + ui.px(8.0);
        let kh = ui.px(15.0);
        let (kx, ky) = (x + ui.px(8.0), y + ui.px(5.0));
        draw_rectangle(kx, ky, kw, kh, alpha(DIM, if empty { 0.10 } else { 0.18 }));
        draw_rectangle_lines(kx, ky, kw, kh, 1.0, alpha(DIM, if empty { 0.25 } else { 0.5 }));
        self.fonts.text_at(
            ui,
            key,
            kx + kw * 0.5,
            ky + kh * 0.5 + ui.cap(Size::Tiny) * 0.5,
            Size::Tiny,
            Face::Hud,
            if empty { FAINT } else { DIM },
            Align::Center,
        );

        let base = y + ui.px(50.0);
        let pop = 1.0 + 0.35 * flash * flash;
        let icon = ui.px(24.0) * pop;
        let icon_color = if empty {
            alpha(FAINT, 0.55)
        } else {
            mix(INK, hue, flash)
        };
        icon_grenade(x + ui.px(20.0), base - ui.cap(Size::Title) * 0.5, icon, icon_color);
        let num_color = if empty { alpha(FAINT, 0.8) } else { mix(INK, hue, flash) };
        self.fonts.text_at(ui, &count.to_string(), x + w - ui.px(10.0), base, Size::Title, Face::Hud, num_color, Align::Right);

        // One pip per grenade carried, under the count, like the round pips.
        let max = crate::game::projectile::GRENADES_MAX.max(1);
        let pip_w = (w - ui.px(20.0)) / max as f32;
        let pip_y = y + h - ui.px(15.0);
        for i in 0..max {
            let lit = i < count;
            let c = if lit { alpha(mix(INK, hue, flash), 0.85) } else { Color::new(0.0, 0.0, 0.0, 0.45) };
            draw_rectangle(x + ui.px(10.0) + i as f32 * pip_w, pip_y, pip_w - ui.px(2.0), ui.px(6.0), c);
        }
    }

    pub(super) fn draw_stance(&self, ui: &Ui, state: &ClientState) {
        let h = ui.px(BOTTOM_PANEL_H);
        let w = ui.px(STANCE_SLOT_W);
        let x = ui.margin + ui.px(VITALS_PANEL_W) + ui.px(SIDE_GAP);
        let y = ui.sh - ui.margin - h;
        let me = &state.me;
        let airborne = me.airborne();
        let stance = me.stance;
        let gait = me.gait;
        let fast = matches!(gait, Gait::Sprint | Gait::Slide);
        // Quiet while running upright on the ground, which is most of the
        // time; lit up for anything else.
        let usual = stance == Stance::Stand && !airborne && gait == Gait::Run;
        panel(x, y, w, h, if usual { 0.55 } else { 0.9 });
        let color = if airborne || fast {
            ACCENT
        } else if usual {
            alpha(DIM, 0.75)
        } else {
            INK
        };
        let floor = y + h - ui.px(14.0);
        let s = ui.px(42.0);
        let lift = if airborne { (me.lift * ui.px(18.0)).clamp(ui.px(2.0), ui.px(7.0)) } else { 0.0 };
        // The floor, and a shadow that shrinks as the figure rises.
        let fw = ui.px(11.0) * (1.0 - lift / ui.px(14.0));
        draw_line(x + w * 0.5 - fw, floor + ui.px(3.0), x + w * 0.5 + fw, floor + ui.px(3.0), ui.px(2.0), alpha(color, 0.35));
        icon_gait(gait, stance, x + w * 0.5, floor - lift, s, color);
        if gait == Gait::Walk {
            // Walking is silent: say so over the figure's shoulder.
            icon_quiet(x + w - ui.px(9.0), y + ui.px(9.0), ui.px(10.0), alpha(GOOD, 0.9));
        }
    }

    /// Where the kill feed starts: under the net graph while it is shown.
    pub(super) fn feed_top(&self, ui: &Ui) -> f32 {
        if self.show_net_graph {
            ui.margin + ui.px(NET_H) + ui.px(10.0)
        } else {
            ui.margin + ui.px(22.0)
        }
    }

    pub(super) fn draw_net_graph(&self, ui: &Ui, state: &ClientState) {
        let net = self.net.borrow();
        let w = ui.px(NET_W);
        let h = ui.px(NET_H);
        let x = ui.sw - ui.margin - w;
        let y = ui.margin;
        panel(x, y, w, h, 1.0);
        let pad = ui.px(10.0);
        let ping_color = |ms: u32| match ms {
            0..=79 => GOOD,
            80..=149 => WARN,
            _ => DANGER,
        };

        // Row 1: ping, big, and packet loss.
        let row1 = y + ui.px(19.0);
        let lw = self.fonts.text(ui, "PING ", x + pad, row1, Size::Tiny, Face::Hud, FAINT);
        let ping = format!("{} MS", state.ping_ms);
        self.fonts.text(ui, &ping, x + pad + lw, row1 + ui.px(1.0), Size::Small, Face::Hud, ping_color(state.ping_ms));
        let loss = state.packet_loss.clamp(0.0, 100.0);
        let loss_color = if loss > 10.0 {
            DANGER
        } else if loss > 2.0 {
            WARN
        } else {
            DIM
        };
        let loss_text = format!("{loss:.1}%");
        let vw = self.fonts.text_at(ui, &loss_text, x + w - pad, row1, Size::Tiny, Face::Hud, loss_color, Align::Right);
        self.fonts.text_at(ui, "LOSS ", x + w - pad - vw, row1, Size::Tiny, Face::Hud, FAINT, Align::Right);

        // The sparkline: one bar per tenth of a second, oldest on the left.
        let gx = x + pad;
        let gw = w - pad * 2.0;
        let gy = y + ui.px(27.0);
        let gh = ui.px(30.0);
        draw_rectangle(gx, gy, gw, gh, Color::new(0.0, 0.0, 0.0, 0.35));
        let peak = net.peak();
        let scale = (peak.max(100) as f32 / 50.0).ceil() * 50.0;
        // Guide at 100 ms: above it, players feel the lag.
        let guide = gy + gh - gh * (100.0 / scale);
        let mut gx0 = gx;
        while gx0 < gx + gw {
            draw_line(gx0, guide, (gx0 + ui.px(3.0)).min(gx + gw), guide, 1.0, alpha(DIM, 0.35));
            gx0 += ui.px(6.0);
        }
        let slot = gw / NET_BINS as f32;
        let bins = net.bins();
        let offset = NET_BINS - bins.len();
        let mut prev: Option<Vec2> = None;
        for (i, b) in bins.enumerate() {
            let bx = gx + (offset + i) as f32 * slot;
            let bh = (b.ping as f32 / scale).clamp(0.0, 1.0) * gh;
            let c = if b.stalled { DANGER } else { ping_color(b.ping) };
            draw_rectangle(bx, gy + gh - bh, (slot - 0.5).max(1.0), bh, alpha(c, if b.stalled { 0.55 } else { 0.28 }));
            let top = vec2(bx + slot * 0.5, gy + gh - bh);
            if let Some(p) = prev {
                draw_line(p.x, p.y, top.x, top.y, ui.px(1.5).max(1.0), alpha(c, 0.95));
            }
            prev = Some(top);
        }
        // The scale, top left: the newest bars are on the right.
        self.fonts.text(ui, &scale.to_string(), gx + ui.px(3.0), gy + ui.cap(Size::Tiny) + ui.px(2.0), Size::Tiny, Face::Hud, alpha(FAINT, 0.9));

        // Rows 3 and 4: frame pacing on the left, the link on the right.
        let col2 = x + ui.px(124.0);
        let row3 = gy + gh + ui.px(17.0);
        let row4 = row3 + ui.px(17.0);
        let pair = |label: &str, value: &str, x: f32, base: f32, color: Color| {
            let lw = self.fonts.text(ui, label, x, base, Size::Tiny, Face::Hud, FAINT);
            self.fonts.text(ui, value, x + lw, base, Size::Tiny, Face::Hud, color);
        };
        let fps_color = if state.fps >= 55.0 { INK } else { WARN };
        pair("FPS ", &format!("{:.0}", state.fps), x + pad, row3, fps_color);
        let avg = if state.fps > 0.5 { 1000.0 / state.fps } else { 0.0 };
        let worst = net.worst_frame_ms().max(avg);
        let hitch = if worst > 50.0 { DANGER } else if worst > 25.0 { WARN } else { INK };
        // Average frame, and the worst in the graph's window.
        pair("FRAME ", &format!("{avg:.1}/{worst:.0}"), x + pad, row4, hitch);
        let jitter = net.jitter();
        pair("JITTER ", &format!("{jitter:.0} MS"), col2, row3, if jitter > 20.0 { WARN } else { INK });
        match net.stale_for() {
            // No label while stale: the warning needs the room.
            Some(s) if s < 10.0 => pair("", &format!("STALE {s:.1}S"), col2, row4, DANGER),
            Some(s) => pair("", &format!("STALE {s:.0}S"), col2, row4, DANGER),
            None => pair("SNAP ", "OK", col2, row4, GOOD),
        }
    }
}
