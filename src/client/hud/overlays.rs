//! Full-screen states: phase banners and the pre-match countdown, the death
//! screen, the scoreboard (and the end-of-match screen built on it), and the
//! lost-connection warning.

use macroquad::prelude::*;

use super::model::*;
use super::style::*;
use super::{Hud, BANNER_LIFE};
use crate::client::state::ClientState;
use crate::game::{GameMode, MatchPhase, Team};
use crate::protocol::{PlayerSnap, FLAG_BOT};

impl Hud {
    pub(super) fn draw_banner(&self, ui: &Ui, state: &ClientState) {
        // The last seconds of warmup count down in the middle of the screen.
        if state.phase == MatchPhase::Warmup
            && state.time_left > 0.0
            && state.time_left <= super::panels::COUNTDOWN_FROM
        {
            let n = state.time_left.ceil() as i32;
            let frac = state.time_left - state.time_left.floor();
            // Each number lands big and settles as its second runs out.
            let settle = 1.0 - frac;
            let scale_a = if frac > 0.85 { (1.0 - frac) / 0.15 } else { 1.0 };
            let y = ui.sh * 0.34;
            self.fonts.text_at(ui, "MATCH STARTS IN", ui.cx, y - ui.px(62.0), Size::Small, Face::Hud, alpha(DIM, 0.9), Align::Center);
            let color = alpha(mix(INK, WARN, settle), scale_a);
            self.fonts.text_at(ui, &n.to_string(), ui.cx, y + ui.px(8.0), Size::Huge, Face::Hud, color, Align::Center);
            return;
        }
        let Some(b) = &self.banner else { return };
        let a = fade(b.age, BANNER_LIFE, 0.08, 0.6);
        let y = ui.sh * 0.30;
        // A band behind the title so it reads over a bright scene.
        let band_h = ui.px(96.0);
        let grow = (b.age / 0.2).min(1.0);
        let band_w = (ui.sw * 0.6).min(ui.px(560.0)) * grow;
        draw_rectangle(ui.cx - band_w * 0.5, y - band_h * 0.62, band_w, band_h, alpha(PANEL, a * 0.8));
        draw_rectangle(ui.cx - band_w * 0.5, y - band_h * 0.62, band_w, ui.px(2.0), alpha(b.color, a));
        draw_rectangle(ui.cx - band_w * 0.5, y + band_h * 0.38 - ui.px(2.0), band_w, ui.px(2.0), alpha(b.color, a));
        self.fonts.text_at(ui, b.title, ui.cx, y + ui.px(4.0), Size::Huge, Face::Hud, alpha(b.color, a), Align::Center);
        self.fonts.text_at(ui, b.subtitle, ui.cx, y + ui.px(26.0), Size::Small, Face::Ui, alpha(DIM, a), Align::Center);
    }

    pub(super) fn draw_death(&self, ui: &Ui, state: &ClientState) {
        draw_rectangle(0.0, 0.0, ui.sw, ui.sh, Color::new(0.0, 0.0, 0.0, 0.35));
        let y = ui.sh * 0.36;
        let lms = state.mode == GameMode::LastManStanding;
        let band_w = (ui.sw * 0.7).min(ui.px(520.0));
        let band_top = y - ui.px(76.0);
        let band_h = ui.px(204.0);
        draw_rectangle(ui.cx - band_w * 0.5, band_top, band_w, band_h, alpha(PANEL, 0.9));
        draw_rectangle(ui.cx - band_w * 0.5, band_top, band_w, ui.px(2.0), alpha(DANGER, 0.8));

        match &self.death {
            Some(d) => {
                let (label, name) = match d.kind {
                    FeedKind::Frag => ("FRAGGED BY", d.killer_name.as_str()),
                    FeedKind::Suicide => ("YOU FRAGGED", "YOURSELF"),
                    FeedKind::World => ("YOU", "DIED"),
                };
                self.fonts.text_at(ui, label, ui.cx, y - ui.px(46.0), Size::Small, Face::Hud, DIM, Align::Center);
                self.fonts.text_at(ui, name, ui.cx, y, Size::Big, Face::Hud, DANGER, Align::Center);

                // Weapon line: silhouette, name, and a headshot tag.
                let wname = if d.grenade {
                    "FRAG GRENADE".to_string()
                } else if d.melee {
                    "MELEE".to_string()
                } else {
                    d.weapon.spec().name.to_uppercase()
                };
                let icon_h = ui.px(12.0);
                let icon_w = icon_h * 2.4;
                let tw = self.fonts.measure(ui, &wname, Size::Small, Face::Hud);
                let hs_label = "HEADSHOT";
                let hs_w = if d.headshot {
                    self.fonts.measure(ui, hs_label, Size::Tiny, Face::Hud) + ui.px(30.0)
                } else {
                    0.0
                };
                let line_y = y + ui.px(32.0);
                if d.kind != FeedKind::World {
                    let total = icon_w + ui.px(10.0) + tw + hs_w;
                    let mut x = ui.cx - total * 0.5;
                    let icon_y = line_y - ui.cap(Size::Small) * 0.5;
                    if d.grenade {
                        icon_grenade(x + icon_w * 0.5, icon_y, icon_h * 1.8, INK);
                    } else if d.melee {
                        icon_knife(x + icon_w * 0.5, icon_y, icon_h * 1.8, INK);
                    } else {
                        icon_weapon(d.weapon, x + icon_w * 0.5, icon_y, icon_h, INK);
                    }
                    x += icon_w + ui.px(10.0);
                    x += self.fonts.text(ui, &wname, x, line_y, Size::Small, Face::Hud, INK);
                    if d.headshot {
                        x += ui.px(14.0);
                        let tag_w = hs_w - ui.px(14.0);
                        let tag_h = ui.px(18.0);
                        let top = line_y - ui.cap(Size::Small) * 0.5 - tag_h * 0.5;
                        draw_rectangle(x, top, tag_w, tag_h, alpha(DANGER, 0.25));
                        icon_headshot(x + ui.px(9.0), top + tag_h * 0.5, ui.px(11.0), DANGER);
                        self.fonts.text(ui, hs_label, x + ui.px(18.0), top + tag_h * 0.5 + ui.cap(Size::Tiny) * 0.5, Size::Tiny, Face::Hud, DANGER);
                    }
                }

                // How the killer is doing: useful, and it softens a loss.
                if d.kind == FeedKind::Frag {
                    if let Some(k) = state.player(d.killer).filter(|k| k.alive()) {
                        let text = format!("{} has {} health and {} armor left", d.killer_name, k.health.max(0), k.armor.max(0));
                        self.fonts.text_at(ui, &text, ui.cx, line_y + ui.px(28.0), Size::Small, Face::Ui, DIM, Align::Center);
                    }
                }
            }
            None => {
                self.fonts.text_at(ui, "GET READY", ui.cx, y, Size::Big, Face::Hud, INK, Align::Center);
            }
        }

        // Respawn countdown with a filling bar.
        let base = ui.sh * 0.36 + ui.px(104.0);
        let bar_w = ui.px(240.0);
        let t = state.me.respawn_in;
        if lms && t <= 0.0 {
            self.fonts.text_at(ui, "Spectating until the next round", ui.cx, base, Size::Body, Face::Ui, INK, Align::Center);
        } else if t > 0.0 {
            let text = format!("RESPAWN IN {t:.1}");
            self.fonts.text_at(ui, &text, ui.cx, base, Size::Body, Face::Hud, INK, Align::Center);
            let fill = 1.0 - (t / crate::game::RESPAWN_DELAY).clamp(0.0, 1.0);
            bar(ui.cx - bar_w * 0.5, base + ui.px(12.0), bar_w, ui.px(4.0), fill, ACCENT, 1.0);
        } else {
            self.fonts.text_at(ui, "RESPAWNING", ui.cx, base, Size::Body, Face::Hud, ACCENT, Align::Center);
        }
    }

    pub(super) fn draw_scoreboard(&self, ui: &Ui, state: &ClientState) {
        let ended = state.phase == MatchPhase::Ended;
        draw_rectangle(0.0, 0.0, ui.sw, ui.sh, Color::new(0.0, 0.0, 0.0, if ended { 0.55 } else { 0.35 }));

        let teams = state.mode.has_teams();
        let row_h = ui.px(25.0);
        let header_h = ui.px(30.0);
        let w = ui.px(640.0).min(ui.sw - ui.margin * 2.0);
        let x = ui.cx - w * 0.5;

        let split;
        let order;
        let sections: Vec<(Option<Team>, i32, &[&PlayerSnap])> = if teams {
            split = split_teams(&state.scoreboard);
            let (red, blue) = state.team_score;
            let mut s = vec![(Some(Team::Red), red, &split.red[..]), (Some(Team::Blue), blue, &split.blue[..])];
            if !split.unassigned.is_empty() {
                s.push((Some(Team::None), 0, &split.unassigned[..]));
            }
            s
        } else {
            order = ranked(&state.scoreboard);
            vec![(None, 0, &order[..])]
        };

        let rows: usize = sections.iter().map(|s| s.2.len()).sum();
        let title_h = if ended { ui.px(118.0) } else { ui.px(56.0) };
        let body_h = header_h + rows as f32 * row_h + sections.len() as f32 * if teams { ui.px(34.0) } else { 0.0 };
        // The personal panel rides under the table once the match is over.
        let summary = self.summary.as_ref().filter(|_| ended);
        let summary_gap = ui.px(12.0);
        let summary_h = summary.map_or(0.0, |_| ui.px(super::summary::SUMMARY_H) + summary_gap);
        let total_h = title_h + body_h + ui.px(40.0) + summary_h - if summary.is_some() { ui.px(28.0) } else { 0.0 };
        // Centred, but kept below the clock and the announcements under it
        // when there is room; a very full board may still have to climb.
        let clear_top = if ended { ui.margin + ui.px(104.0) } else { ui.margin };
        let fit_top = (ui.sh - ui.margin - total_h).max(ui.margin);
        let mut y = ((ui.sh - total_h) * 0.5).max(clear_top).min(fit_top);

        // Title block.
        if ended {
            self.fonts.text_at(ui, "MATCH OVER", ui.cx, y + ui.px(48.0), Size::Huge, Face::Hud, INK, Align::Center);
            let (line, color) = match winner(state.mode, state.team_score, &state.scoreboard) {
                Winner::Team(Team::Red) => ("RED TEAM WINS".to_string(), TEAM_RED),
                Winner::Team(Team::Blue) => ("BLUE TEAM WINS".to_string(), TEAM_BLUE),
                Winner::Team(Team::None) | Winner::Nobody => (String::new(), INK),
                Winner::Draw => ("DRAW".to_string(), WARN),
                Winner::Player(name) if state.player(state.my_id).map(|p| p.name == name).unwrap_or(false) => {
                    ("YOU WIN".to_string(), ACCENT)
                }
                Winner::Player(name) => (format!("{name} WINS"), WARN),
            };
            self.fonts.text_at(ui, &line, ui.cx, y + ui.px(84.0), Size::Title, Face::Hud, color, Align::Center);
            if state.time_left > 0.0 {
                let next = format!("Next match in {}", format_clock(state.time_left));
                self.fonts.text_at(ui, &next, ui.cx, y + ui.px(108.0), Size::Small, Face::Ui, DIM, Align::Center);
            }
        } else {
            self.fonts.text_at(ui, &state.mode.title().to_uppercase(), ui.cx, y + ui.px(30.0), Size::Title, Face::Hud, INK, Align::Center);
            let sub = format!("{}  -  {}", state.map.name, format_clock(state.time_left.max(0.0)));
            self.fonts.text_at(ui, &sub, ui.cx, y + ui.px(50.0), Size::Small, Face::Ui, DIM, Align::Center);
        }
        y += title_h;

        // Column layout, right-aligned numbers.
        let col_ping = x + w - ui.px(16.0);
        let col_deaths = col_ping - ui.px(80.0);
        let col_frags = col_deaths - ui.px(80.0);
        let col_name = x + ui.px(48.0);
        let col_rank = x + ui.px(30.0);

        // Denser than the other panels: this one is read, not glanced at.
        draw_rectangle(x, y, w, body_h + ui.px(8.0), alpha(PANEL, 1.4));
        panel(x, y, w, body_h + ui.px(8.0), 1.0);
        let head_base = y + header_h * 0.5 + ui.cap(Size::Tiny) * 0.5;
        for (label, cx, align) in [
            ("PLAYER", col_name, Align::Left),
            ("FRAGS", col_frags, Align::Right),
            ("DEATHS", col_deaths, Align::Right),
            ("PING", col_ping, Align::Right),
        ] {
            self.fonts.text_at(ui, label, cx, head_base, Size::Tiny, Face::Hud, FAINT, align);
        }
        y += header_h;

        let mut rank = 0;
        for (team, score, players) in sections {
            if let Some(team) = team {
                let tc = team_color(team);
                let label = match team {
                    Team::Red => "RED TEAM",
                    Team::Blue => "BLUE TEAM",
                    Team::None => "UNASSIGNED",
                };
                let sy = y + ui.px(4.0);
                let sh = ui.px(26.0);
                draw_rectangle(x + ui.px(4.0), sy, w - ui.px(8.0), sh, alpha(tc, 0.16));
                draw_rectangle(x + ui.px(4.0), sy, ui.px(3.0), sh, tc);
                let base = sy + sh * 0.5 + ui.cap(Size::Small) * 0.5;
                self.fonts.text(ui, label, col_name, base, Size::Small, Face::Hud, tc);
                if team != Team::None {
                    self.fonts.text_at(ui, &score.to_string(), col_frags, base, Size::Body, Face::Hud, INK, Align::Right);
                    let count = format!("{} PLAYERS", players.len());
                    self.fonts.text_at(ui, &count, col_ping, base, Size::Tiny, Face::Hud, DIM, Align::Right);
                }
                y += ui.px(34.0);
                rank = 0;
            }
            for p in players.iter() {
                rank += 1;
                self.draw_score_row(ui, state, p, rank, y, x, w, row_h, [col_rank, col_name, col_frags, col_deaths, col_ping]);
                y += row_h;
            }
        }

        if let Some(s) = summary {
            self.draw_summary(ui, s, x, y + ui.px(8.0) + summary_gap, w, state.time);
        }
        if !ended {
            self.fonts.text_at(ui, "hold TAB", ui.cx, y + ui.px(30.0), Size::Tiny, Face::Hud, FAINT, Align::Center);
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_score_row(&self, ui: &Ui, state: &ClientState, p: &PlayerSnap, rank: usize, y: f32, x: f32, w: f32, row_h: f32, cols: [f32; 5]) {
        let [col_rank, col_name, col_frags, col_deaths, col_ping] = cols;
        let me = p.id == state.my_id;
        if me {
            draw_rectangle(x + ui.px(4.0), y, w - ui.px(8.0), row_h - ui.px(2.0), alpha(ACCENT, 0.16));
            draw_rectangle(x + ui.px(4.0), y, ui.px(3.0), row_h - ui.px(2.0), ACCENT);
        } else if rank.is_multiple_of(2) {
            draw_rectangle(x + ui.px(4.0), y, w - ui.px(8.0), row_h - ui.px(2.0), Color::new(1.0, 1.0, 1.0, 0.025));
        }
        let base = y + row_h * 0.5 + ui.cap(Size::Small) * 0.5 - ui.px(1.0);
        let dim_dead = if p.alive() { 1.0 } else { 0.55 };
        let name_color = alpha(if me { ACCENT } else { INK }, dim_dead);
        self.fonts.text_at(ui, &rank.to_string(), col_rank, base, Size::Small, Face::Hud, FAINT, Align::Right);
        let nw = self.fonts.text(ui, &p.name, col_name, base, Size::Small, Face::Ui, name_color);
        if p.flags & FLAG_BOT != 0 {
            let tx = col_name + nw + ui.px(8.0);
            let tw = self.fonts.measure(ui, "BOT", Size::Tiny, Face::Hud) + ui.px(8.0);
            let th = ui.px(15.0);
            let top = y + (row_h - th) * 0.5 - ui.px(1.0);
            draw_rectangle(tx, top, tw, th, alpha(DIM, 0.22));
            self.fonts.text(ui, "BOT", tx + ui.px(4.0), top + th * 0.5 + ui.cap(Size::Tiny) * 0.5, Size::Tiny, Face::Hud, DIM);
        }
        self.fonts.text_at(ui, &p.frags.to_string(), col_frags, base, Size::Body, Face::Hud, INK, Align::Right);
        self.fonts.text_at(ui, &p.deaths.to_string(), col_deaths, base, Size::Small, Face::Hud, DIM, Align::Right);
        let ping = if p.flags & FLAG_BOT != 0 { "-".to_string() } else { p.ping.to_string() };
        let ping_color = match p.ping {
            _ if p.flags & FLAG_BOT != 0 => FAINT,
            0..=79 => DIM,
            80..=149 => WARN,
            _ => DANGER,
        };
        self.fonts.text_at(ui, &ping, col_ping, base, Size::Small, Face::Hud, ping_color, Align::Right);
    }

    pub(super) fn draw_stalled(&self, ui: &Ui, state: &ClientState) {
        let w = ui.px(340.0);
        let h = ui.px(56.0);
        let x = ui.cx - w * 0.5;
        let y = ui.sh * 0.22;
        tagged_panel(x, y, w, h, WARN, 1.0, ui);
        // Spinner: a rotating arc, so the player can see the game is not frozen.
        let sc = vec2(x + ui.px(30.0), y + h * 0.5);
        let r = ui.px(10.0);
        draw_circle_lines(sc.x, sc.y, r + ui.px(1.5), ui.px(3.0), alpha(WARN, 0.2));
        draw_arc(sc.x, sc.y, 32, r, (state.time * 360.0) % 360.0, ui.px(3.0), 100.0, WARN);
        let tx = x + ui.px(54.0);
        self.fonts.text(ui, "CONNECTION INTERRUPTED", tx, y + ui.px(25.0), Size::Small, Face::Hud, WARN);
        self.fonts.text(ui, "waiting for the server...", tx, y + ui.px(44.0), Size::Small, Face::Ui, DIM);
    }
}
