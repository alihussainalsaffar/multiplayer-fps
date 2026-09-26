//! The edges of the screen: match clock, stats, kill feed, health and armour,
//! ammo, weapon bar, pickup toasts and chat.

use macroquad::prelude::*;

use super::model::*;
use super::style::*;
use super::{Hud, NOTICE_LIFE, SWITCH_LIFE, TOAST_LIFE};
use crate::client::settings::Settings;
use crate::client::state::ClientState;
use crate::game::weapons::ALL_WEAPONS;
use crate::game::{MatchPhase, PickupKind, Team, MAX_ARMOR, MAX_HEALTH, OVERHEAL_HEALTH};

const SUICIDE: &str = "SUICIDE";
/// What a warmup is for, under its banner.
pub(super) const WARMUP_NOTE: &str = "kills don't count - practice";
const WARMUP_W: f32 = 300.0;
/// The last seconds of a warmup count down big in the middle of the screen.
pub(super) const COUNTDOWN_FROM: f32 = 10.0;

impl Hud {
    // ------------------------------------------------------------ top centre

    pub(super) fn draw_match_info(&self, ui: &Ui, state: &ClientState) {
        let top = ui.margin;
        let box_w = ui.px(112.0);
        let box_h = ui.px(44.0);
        let x = ui.cx - box_w * 0.5;
        panel(x, top, box_w, box_h, 1.0);

        let t = state.time_left;
        let timed = t > 0.0;
        let clock = if timed { format_clock(t) } else { "--:--".to_string() };
        let urgent = timed && state.phase == MatchPhase::Live && t <= 30.0;
        let color = if urgent && t <= 10.0 {
            let pulse = (t.fract() * std::f32::consts::TAU).cos() * 0.5 + 0.5;
            mix(DANGER, INK, pulse * 0.4)
        } else if urgent {
            WARN
        } else {
            INK
        };
        let clock_base = top + box_h * 0.5 + ui.cap(Size::Title) * 0.5 - ui.px(5.0);
        self.fonts.text_at(ui, &clock, ui.cx, clock_base, Size::Title, Face::Hud, color, Align::Center);
        let phase_label = match state.phase {
            MatchPhase::Warmup => "WARMUP",
            MatchPhase::Live => "LIVE",
            MatchPhase::Ended => "NEXT MATCH",
        };
        self.fonts.text_at(ui, phase_label, ui.cx, top + box_h - ui.px(5.0), Size::Tiny, Face::Hud, DIM, Align::Center);

        let side_w = ui.px(64.0);
        if state.mode.has_teams() {
            let (red, blue) = state.team_score;
            for (score, team, sx) in [
                (red, Team::Red, x - side_w - ui.px(4.0)),
                (blue, Team::Blue, x + box_w + ui.px(4.0)),
            ] {
                let tc = team_color(team);
                draw_rectangle(sx, top, side_w, box_h, alpha(mix(PANEL, tc, 0.28), 0.85));
                draw_rectangle(sx, top + box_h - ui.px(3.0), side_w, ui.px(3.0), tc);
                self.fonts.text_at(
                    ui,
                    &score.to_string(),
                    sx + side_w * 0.5,
                    clock_base,
                    Size::Title,
                    Face::Hud,
                    INK,
                    Align::Center,
                );
            }
        }

        // Mode, and where I stand in it.
        let mut line = state.mode.title().to_uppercase();
        if !state.mode.has_teams() {
            if let Some((rank, of)) = placement(&state.scoreboard, state.my_id) {
                line = format!("{line}  -  {} OF {of}", ordinal(rank).to_uppercase());
            }
        }
        let below = top + box_h + ui.px(16.0);
        self.fonts.text_at(ui, &line, ui.cx, below, Size::Tiny, Face::Hud, DIM, Align::Center);

        let mut y = below + ui.px(22.0);
        if state.phase == MatchPhase::Warmup {
            y = self.draw_warmup(ui, state, below + ui.px(8.0)) + ui.px(20.0);
        }

        for (text, age) in self.notices.iter().rev() {
            let a = fade(age, NOTICE_LIFE, 0.15, 0.8);
            self.fonts.text_at(ui, text, ui.cx, y, Size::Body, Face::Ui, alpha(INK, a), Align::Center);
            y += ui.px(24.0);
        }
    }

    /// The warmup banner under the match clock: what it is, how long is
    /// left, and that none of it counts. Returns the bottom edge.
    fn draw_warmup(&self, ui: &Ui, state: &ClientState, top: f32) -> f32 {
        let t = state.time_left;
        let w = ui.px(WARMUP_W);
        let h = ui.px(52.0);
        let x = ui.cx - w * 0.5;
        let pulse = (state.time * 2.4).sin() * 0.5 + 0.5;
        tagged_panel(x, top, w, h, WARN, 0.95, ui);
        draw_rectangle_lines(x, top, w, h, ui.px(1.0), alpha(WARN, 0.25 + 0.25 * pulse));
        let pad = ui.px(12.0);
        let row = top + ui.px(24.0);
        self.fonts.text(ui, "WARMUP", x + pad, row, Size::Title, Face::Hud, WARN);
        // The time left, or what it is waiting for.
        let (clock, size) = if t > 0.0 {
            (format_clock(t), Size::Title)
        } else {
            ("WAITING FOR PLAYERS".to_string(), Size::Tiny)
        };
        let last = t > 0.0 && t <= COUNTDOWN_FROM;
        let clock_color = if last { mix(INK, WARN, pulse) } else { INK };
        let base = if t > 0.0 { row } else { row - ui.px(6.0) };
        self.fonts.text_at(ui, &clock, x + w - pad, base, size, Face::Hud, clock_color, Align::Right);
        self.fonts.text_at(ui, WARMUP_NOTE, ui.cx, top + h - ui.px(9.0), Size::Small, Face::Ui, DIM, Align::Center);
        top + h
    }

    // ------------------------------------------------------------- top right

    pub(super) fn draw_stats(&self, ui: &Ui, state: &ClientState, settings: &Settings) {
        if !settings.show_fps {
            return;
        }
        let right = ui.sw - ui.margin;
        let base = ui.margin + ui.cap(Size::Tiny);
        let ping_color = match state.ping_ms {
            0..=79 => DIM,
            80..=149 => WARN,
            _ => DANGER,
        };
        let ping = format!("{} MS", state.ping_ms);
        let w = self.fonts.text_at(ui, &ping, right, base, Size::Tiny, Face::Hud, ping_color, Align::Right);
        let fps_color = if state.fps >= 50.0 { GOOD } else { WARN };
        let fps = format!("{:.0} FPS", state.fps);
        self.fonts.text_at(ui, &fps, right - w - ui.px(14.0), base, Size::Tiny, Face::Hud, fps_color, Align::Right);
    }

    pub(super) fn draw_feed(&self, ui: &Ui, state: &ClientState) {
        let right = ui.sw - ui.margin;
        let mut y = self.feed_top(ui);
        let row_h = ui.px(26.0);
        let pad = ui.px(9.0);
        let gap = ui.px(8.0);
        let icon_h = ui.px(11.0);
        let icon_w = icon_h * 2.4;
        let head = ui.px(15.0);
        let size = Size::Small;
        let font_px = ui.font_px(size);
        let base_off = row_h * 0.5 + ui.cap(size) * 0.5;
        let teams = state.mode.has_teams();
        let name_color = |team: Team, me: bool| {
            if teams {
                team_color(team)
            } else if me {
                ACCENT
            } else {
                INK
            }
        };

        for (e, age) in self.feed.iter().rev() {
            let (cached_px, mut kw, mut vw) = e.widths.get();
            if cached_px != font_px {
                kw = self.fonts.measure(ui, &e.killer, size, Face::Ui);
                vw = self.fonts.measure(ui, &e.victim, size, Face::Ui);
                e.widths.set((font_px, kw, vw));
            }
            let lead = match e.kind {
                FeedKind::Frag => kw + gap,
                FeedKind::Suicide | FeedKind::World => 0.0,
            };
            let hs = if e.headshot { head + ui.px(4.0) } else { 0.0 };
            // A suicide has no killer to name, so it says so after the victim.
            let tail = if e.kind == FeedKind::Suicide {
                gap + self.fonts.measure(ui, SUICIDE, Size::Tiny, Face::Hud)
            } else {
                0.0
            };
            let w = pad + lead + icon_w + hs + gap + vw + tail + pad;
            let a = fade(age, FEED_LIFE, 0.12, 0.7);
            // Slides in from the right as it appears.
            let slide = (1.0 - (age / 0.15).min(1.0)).powi(2) * ui.px(40.0);
            let x = right - w + slide;

            let tag = if e.by_me {
                ACCENT
            } else if e.on_me {
                DANGER
            } else {
                PANEL_EDGE
            };
            panel(x, y, w, row_h, a);
            if e.by_me || e.on_me {
                draw_rectangle(x, y, w, row_h, alpha(tag, 0.16 * a));
                draw_rectangle(x, y, ui.px(3.0), row_h, alpha(tag, a));
            }

            let base = y + base_off;
            let mut cx = x + pad;
            if e.kind == FeedKind::Frag {
                self.fonts.text(ui, &e.killer, cx, base, size, Face::Ui, alpha(name_color(e.killer_team, e.by_me), a));
                cx += kw + gap;
            }
            let mid = y + row_h * 0.5;
            if e.kind == FeedKind::World {
                icon_world(cx + icon_w * 0.5, mid, icon_h * 1.2, alpha(DIM, a));
            } else if e.grenade {
                // A grenade is narrower than a gun: centred in the same slot.
                icon_grenade(cx + icon_w * 0.5, mid, icon_h * 1.7, alpha(DIM, a));
            } else if e.melee {
                icon_knife(cx + icon_w * 0.5, mid, icon_h * 1.7, alpha(DIM, a));
            } else {
                icon_weapon(e.weapon, cx + icon_w * 0.5, mid, icon_h, alpha(DIM, a));
            }
            cx += icon_w;
            if e.headshot {
                icon_headshot(cx + ui.px(4.0) + head * 0.5, mid, head, alpha(DANGER, a));
                cx += hs;
            }
            cx += gap;
            cx += self.fonts.text(ui, &e.victim, cx, base, size, Face::Ui, alpha(name_color(e.victim_team, e.on_me), a));
            if e.kind == FeedKind::Suicide {
                self.fonts.text(ui, SUICIDE, cx + gap, base - ui.px(1.0), Size::Tiny, Face::Hud, alpha(FAINT, a));
            }
            y += row_h + ui.px(4.0);
        }
    }

    // ----------------------------------------------------------- bottom left

    pub(super) fn draw_vitals(&self, ui: &Ui, state: &ClientState) {
        let Some(snap) = &state.my_snap else { return };
        let h = ui.px(72.0);
        let w = ui.px(262.0);
        let x = ui.margin;
        let y = ui.sh - ui.margin - h;
        panel(x, y, w, h, 1.0);

        let health = snap.health.max(0);
        let hc = health_color(health);

        // Damage trail: a pale segment that drains after the real bar drops.
        let (ghost, then) = self.ghost.get();
        let dt = (state.time - then).clamp(0.0, 0.1);
        let hf = health as f32;
        let ghost = if ghost < hf || ghost > OVERHEAL_HEALTH as f32 { hf } else { (ghost - dt * 60.0).max(hf) };
        self.ghost.set((ghost, state.time));

        let hurt = self.hurt_flash;
        let shake = if hurt > 0.2 { (state.time * 60.0).sin() * ui.px(2.0) * hurt } else { 0.0 };
        let icon = ui.px(20.0);
        let pad = ui.px(14.0);
        let num_base = y + ui.px(46.0);
        let icon_y = num_base - ui.cap(Size::Big) * 0.5;
        icon_cross(x + pad + icon * 0.5, icon_y, icon, hc);
        // A hard blink, not a blend: green fading into red passes through mud.
        let num_color = if hurt > 0.55 { DANGER } else { hc };
        let nx = x + pad + icon + ui.px(10.0) + shake;
        self.fonts.text(ui, &health.to_string(), nx, num_base, Size::Big, Face::Hud, num_color);

        let bar_x = x + pad;
        let bar_w = ui.px(126.0);
        let bar_y = y + h - ui.px(15.0);
        let bar_h = ui.px(6.0);
        let max = MAX_HEALTH as f32;
        bar(bar_x, bar_y, bar_w, bar_h, 0.0, hc, 1.0);
        if ghost > hf {
            draw_rectangle(bar_x, bar_y, bar_w * (ghost.min(max) / max), bar_h, alpha(INK, 0.55));
        }
        draw_rectangle(bar_x, bar_y, bar_w * (hf.min(max) / max), bar_h, hc);
        if health > MAX_HEALTH {
            // Overheal rides on top of the full bar as its own band.
            let over = (health - MAX_HEALTH) as f32 / (OVERHEAL_HEALTH - MAX_HEALTH) as f32;
            draw_rectangle(bar_x, bar_y - ui.px(4.0), bar_w * over.min(1.0), ui.px(3.0), OVERHEAL);
            self.fonts.text(ui, "OVERHEAL", bar_x, bar_y - ui.px(7.0), Size::Tiny, Face::Hud, alpha(OVERHEAL, 0.9));
        }

        // Armour column.
        let ax = x + ui.px(160.0);
        let armor = snap.armor.max(0);
        let ac = if armor > 0 { ARMOR } else { FAINT };
        let aicon = ui.px(16.0);
        let abase = y + ui.px(42.0);
        icon_shield(ax + aicon * 0.5, abase - ui.cap(Size::Title) * 0.5, aicon, ac);
        self.fonts.text(ui, &armor.to_string(), ax + aicon + ui.px(8.0), abase, Size::Title, Face::Hud, if armor > 0 { INK } else { FAINT });
        bar(ax, bar_y, ui.px(86.0), bar_h, armor as f32 / MAX_ARMOR as f32, ARMOR, 1.0);
        self.fonts.text(ui, "HEALTH", bar_x, y + ui.px(15.0), Size::Tiny, Face::Hud, FAINT);
        self.fonts.text(ui, "ARMOR", ax, y + ui.px(15.0), Size::Tiny, Face::Hud, FAINT);
    }

    // ---------------------------------------------------------- bottom right

    pub(super) fn draw_ammo(&self, ui: &Ui, state: &ClientState) {
        let Some(snap) = &state.my_snap else { return };
        let weapon = state.me.weapon;
        let spec = weapon.spec();
        let h = ui.px(72.0);
        let w = ui.px(236.0);
        let x = ui.sw - ui.margin - w;
        let y = ui.sh - ui.margin - h;
        panel(x, y, w, h, 1.0);
        let pad = ui.px(14.0);
        let right = x + w - pad;

        // Mirrors the health panel: label top-left, status top-right.
        let label_base = y + ui.px(15.0);
        self.fonts.text(ui, &spec.name.to_uppercase(), x + pad, label_base, Size::Tiny, Face::Hud, FAINT);

        // The server's numbers belong to the weapon it thinks is in hand; while
        // a switch is in flight they are for the old one, so show a dash.
        let known = snap.weapon == weapon;
        let (mag, reserve) = (snap.mag, snap.reserve);
        let empty = known && mag == 0;
        let dry = known && empty && reserve == 0 && !spec.infinite_reserve;
        let mag_color = if empty {
            mix(DANGER, INK, 0.15 * (1.0 - self.dry_flash))
        } else if known && (mag as f32) <= spec.magazine as f32 * 0.25 {
            WARN
        } else {
            INK
        };
        let base = y + ui.px(48.0);
        let reserve_text = if !known {
            "-".to_string()
        } else if spec.infinite_reserve {
            String::new()
        } else {
            reserve.to_string()
        };
        let mut cursor = right;
        if spec.infinite_reserve {
            // A drawn infinity, so it does not depend on the font having the glyph.
            let r = ui.px(5.5);
            let cy = base - ui.cap(Size::Title) * 0.5;
            let cx = cursor - r * 2.0;
            draw_circle_lines(cx - r, cy, r, ui.px(2.2), DIM);
            draw_circle_lines(cx + r, cy, r, ui.px(2.2), DIM);
            cursor -= r * 4.0 + ui.px(4.0);
        } else {
            cursor -= self.fonts.text_at(ui, &reserve_text, cursor, base, Size::Title, Face::Hud, DIM, Align::Right);
        }
        cursor -= self.fonts.text_at(ui, "/", cursor - ui.px(6.0), base, Size::Title, Face::Hud, FAINT, Align::Right) + ui.px(12.0);
        let mag_text = if known { mag.to_string() } else { "-".to_string() };
        let shake = self.dry_flash * (state.time * 70.0).sin() * ui.px(3.0);
        self.fonts.text_at(ui, &mag_text, cursor + shake, base, Size::Big, Face::Hud, mag_color, Align::Right);

        // Round pips, or the reload bar while reloading.
        let bar_y = y + h - ui.px(15.0);
        let bar_x = x + pad;
        let bar_w = w - pad * 2.0;
        let bar_h = ui.px(6.0);
        if let Some(p) = state.me.reload {
            bar(bar_x, bar_y, bar_w, bar_h, p, ACCENT, 1.0);
        } else if known {
            let n = spec.magazine.max(1);
            let slot = bar_w / n as f32;
            let gap = if slot > ui.px(4.0) { ui.px(1.5) } else { 0.0 };
            for i in 0..n {
                let lit = i < mag;
                let px = bar_x + i as f32 * slot;
                let c = if lit { alpha(mag_color, 0.95) } else { Color::new(0.0, 0.0, 0.0, 0.45) };
                draw_rectangle(px, bar_y, slot - gap, bar_h, c);
            }
        }
        let blink = (state.time * 3.0).fract() < 0.6;
        let status = if state.me.reload.is_some() {
            Some(("RELOADING", ACCENT))
        } else if dry {
            Some(("NO AMMO", DANGER))
        } else if empty && blink {
            Some(("RELOAD", WARN))
        } else {
            None
        };
        if let Some((text, color)) = status {
            self.fonts.text_at(ui, text, right, label_base, Size::Tiny, Face::Hud, color, Align::Right);
        }
    }

    // --------------------------------------------------------- bottom centre

    pub(super) fn draw_weapon_bar(&self, ui: &Ui, state: &ClientState) {
        let Some(snap) = &state.my_snap else { return };
        let slot_w = ui.px(48.0);
        let slot_h = ui.px(38.0);
        let gap = ui.px(6.0);
        let total = slot_w * 5.0 + gap * 4.0;
        let x0 = ui.cx - total * 0.5;
        let y = ui.sh - ui.margin - slot_h;
        let current = state.me.weapon;
        // A pop on switch: the new slot swells and settles over 0.3 s.
        let pop = (1.0 - self.switch_age / 0.3).max(0.0);

        for (i, weapon) in ALL_WEAPONS.iter().copied().enumerate() {
            let owned = snap.has(weapon);
            let selected = weapon == current;
            let scale = if selected { 1.0 + 0.16 * pop * pop } else { 1.0 };
            let (w, h) = (slot_w * scale, slot_h * scale);
            let x = x0 + i as f32 * (slot_w + gap) - (w - slot_w) * 0.5;
            let yy = y - (h - slot_h);
            if selected {
                draw_rectangle(x, yy, w, h, alpha(mix(PANEL, ACCENT, 0.22), 0.9));
                draw_rectangle_lines(x, yy, w, h, ui.px(2.0), mix(ACCENT, INK, pop));
            } else if owned {
                panel(x, yy, w, h, 1.0);
            } else {
                draw_rectangle_lines(x, yy, w, h, 1.0, alpha(PANEL_EDGE, 1.2));
            }
            let icon_color = if selected {
                INK
            } else if owned {
                DIM
            } else {
                alpha(FAINT, 0.35)
            };
            icon_weapon(weapon, x + w * 0.5, yy + h * 0.56, ui.px(12.5) * scale, icon_color);
            let num_color = if selected { ACCENT } else if owned { DIM } else { alpha(FAINT, 0.5) };
            self.fonts.text(ui, &weapon.slot().to_string(), x + ui.px(4.0), yy + ui.px(12.0), Size::Tiny, Face::Hud, num_color);
        }

        if self.switch_age < SWITCH_LIFE {
            let a = fade(self.switch_age, SWITCH_LIFE, 0.05, 0.5);
            self.fonts.text_at(
                ui,
                &current.spec().name.to_uppercase(),
                ui.cx,
                y - ui.px(12.0),
                Size::Body,
                Face::Hud,
                alpha(INK, a),
                Align::Center,
            );
        }
    }

    pub(super) fn draw_toasts(&self, ui: &Ui) {
        let mut y = ui.sh - ui.margin - ui.px(38.0) - ui.px(40.0);
        if self.switch_age < SWITCH_LIFE {
            y -= ui.px(24.0);
        }
        for (kind, age) in self.toasts.iter().rev() {
            let a = fade(age, TOAST_LIFE, 0.1, 0.5);
            let rise = (1.0 - (age / 0.2).min(1.0)) * ui.px(8.0);
            let label = match kind {
                PickupKind::Health => "+25 HEALTH".to_string(),
                PickupKind::MegaHealth => "+50 MEGA HEALTH".to_string(),
                PickupKind::Armor => "+50 ARMOR".to_string(),
                PickupKind::Ammo => "AMMO".to_string(),
                PickupKind::Weapon(w) => w.spec().name.to_uppercase(),
            };
            let color = pickup_color(*kind);
            let w = self.fonts.measure(ui, &label, Size::Small, Face::Hud);
            let icon = ui.px(12.0);
            let x = ui.cx - (w + icon + ui.px(8.0)) * 0.5;
            let base = y + rise;
            let mid = base - ui.cap(Size::Small) * 0.5;
            match kind {
                PickupKind::Weapon(weapon) => icon_weapon(*weapon, x + icon * 0.5, mid, icon * 0.5, alpha(color, a)),
                _ => icon_pickup(*kind, x + icon * 0.5, mid, icon, a),
            }
            self.fonts.text(ui, &label, x + icon + ui.px(8.0), base, Size::Small, Face::Hud, alpha(color, a));
            y -= ui.px(22.0);
        }
    }

    // -------------------------------------------------------------- chat

    pub(super) fn draw_chat(&self, ui: &Ui, state: &ClientState) {
        let typing = state.chat_input.is_some();
        let x = ui.margin;
        let mut y = ui.sh - ui.margin - ui.px(72.0) - ui.px(16.0);
        let line_h = ui.px(22.0);
        let size = Size::Small;

        if let Some(text) = &state.chat_input {
            let h = ui.px(28.0);
            let w = ui.px(420.0).min(ui.sw - ui.margin * 2.0);
            let top = y - h;
            panel(x, top, w, h, 1.0);
            draw_rectangle(x, top, ui.px(3.0), h, ACCENT);
            let base = top + h * 0.5 + ui.cap(size) * 0.5;
            let lx = x + ui.px(10.0);
            let label_w = self.fonts.text(ui, "SAY", lx, base, Size::Tiny, Face::Hud, ACCENT);
            let tx = lx + label_w + ui.px(10.0);
            // Keep the tail of a long line in view.
            let room = w - (tx - x) - ui.px(14.0);
            let mut shown: &str = text;
            let mut tw = self.fonts.measure(ui, shown, size, Face::Ui);
            while tw > room && !shown.is_empty() {
                let cut = shown.char_indices().nth(4).map(|(i, _)| i).unwrap_or(shown.len());
                shown = &shown[cut..];
                tw = self.fonts.measure(ui, shown, size, Face::Ui);
            }
            self.fonts.text(ui, shown, tx, base, size, Face::Ui, INK);
            if (state.time * 2.0).fract() < 0.55 {
                let caret_x = tx + tw + ui.px(2.0);
                draw_rectangle(caret_x, base - ui.cap(size) - ui.px(1.0), ui.px(2.0), ui.cap(size) + ui.px(3.0), ACCENT);
            }
            y = top - ui.px(8.0);
        }

        let teams = state.mode.has_teams();
        for (line, age) in self.chat.iter().rev() {
            let a = if typing { 1.0 } else { fade(age, self.chat.life(), 0.1, 1.0) };
            if a <= 0.0 {
                continue;
            }
            // Team chat wears the team's colour; with no team, the accent.
            let tc = if line.team == Team::None { ACCENT } else { team_color(line.team) };
            let name_color = if teams || line.team_only {
                tc
            } else if line.mine {
                ACCENT
            } else {
                mix(INK, ACCENT, 0.35)
            };
            let text_color = if line.team_only { mix(INK, tc, 0.3) } else { INK };
            let base = y - ui.px(6.0);
            let row_top = y - line_h;
            let row_h = line_h - ui.px(2.0);
            let tag = "TEAM";
            let tag_w = if line.team_only {
                self.fonts.measure(ui, tag, Size::Tiny, Face::Hud) + ui.px(10.0)
            } else {
                0.0
            };
            let lead = if line.team_only { tag_w + ui.px(6.0) } else { 0.0 };
            let nw = self.fonts.measure(ui, &line.name, size, Face::Ui);
            let colon = self.fonts.measure(ui, ": ", size, Face::Ui);
            let tw = self.fonts.measure(ui, &line.text, size, Face::Ui);
            let w = lead + nw + colon + tw + ui.px(16.0);
            draw_rectangle(x, row_top, w, row_h, alpha(PANEL, a * 0.8));
            let mut cx = x + ui.px(8.0);
            if line.team_only {
                draw_rectangle(x, row_top, w, row_h, alpha(tc, a * 0.10));
                draw_rectangle(x, row_top, ui.px(3.0), row_h, alpha(tc, a));
                let th = row_h - ui.px(6.0);
                let top = row_top + ui.px(3.0);
                draw_rectangle(cx, top, tag_w, th, alpha(tc, a * 0.28));
                let tag_base = top + th * 0.5 + ui.cap(Size::Tiny) * 0.5;
                self.fonts.text(ui, tag, cx + ui.px(5.0), tag_base, Size::Tiny, Face::Hud, alpha(mix(INK, tc, 0.5), a));
                cx += lead;
            }
            cx += self.fonts.text(ui, &line.name, cx, base, size, Face::Ui, alpha(name_color, a));
            cx += self.fonts.text(ui, ": ", cx, base, size, Face::Ui, alpha(DIM, a));
            self.fonts.text(ui, &line.text, cx, base, size, Face::Ui, alpha(text_color, a));
            y -= line_h;
        }
    }
}
