//! The personal panel on the results screen: K/D, streak, accuracy per
//! weapon and the medals earned this match.

use macroquad::prelude::*;

use super::medals::{draw_emblem, medal_color};
use super::model::*;
use super::style::*;
use super::Hud;

/// Height in design pixels, so the scoreboard can make room for it.
pub(super) const SUMMARY_H: f32 = 138.0;
const LIST_ROWS: usize = 4;

impl Hud {
    pub(super) fn draw_summary(&self, ui: &Ui, s: &MatchSummary, x: f32, y: f32, w: f32, time: f32) {
        let h = ui.px(SUMMARY_H);
        draw_rectangle(x, y, w, h, alpha(PANEL, 1.4));
        tagged_panel(x, y, w, h, ACCENT, 1.0, ui);
        let pad = ui.px(18.0);
        let head = y + ui.px(20.0);
        let label = |text: &str, x: f32| {
            self.fonts.text(ui, text, x, head, Size::Tiny, Face::Hud, FAINT);
        };

        // Column A: K/D big, then the counting stats.
        let ax = x + pad;
        let aw = ui.px(140.0);
        label("YOUR MATCH", ax);
        let kd = s.kd();
        let kd_color = if s.kills == 0 && s.deaths == 0 {
            DIM
        } else if kd >= 1.0 {
            GOOD
        } else {
            INK
        };
        let kd_base = y + ui.px(66.0);
        let kdw = self.fonts.text(ui, &format!("{kd:.2}"), ax, kd_base, Size::Big, Face::Hud, kd_color);
        self.fonts.text(ui, "K/D", ax + kdw + ui.px(6.0), kd_base, Size::Tiny, Face::Hud, DIM);
        let rows = [
            [("KILLS", s.kills), ("DEATHS", s.deaths)],
            [("STREAK", s.best_streak), ("HEADS", s.headshots)],
        ];
        for (r, row) in rows.iter().enumerate() {
            let base = y + ui.px(96.0) + r as f32 * ui.px(20.0);
            for (c, (name, value)) in row.iter().enumerate() {
                let cx = ax + c as f32 * aw * 0.52;
                let lw = self.fonts.text(ui, name, cx, base, Size::Tiny, Face::Hud, FAINT);
                self.fonts.text(ui, &value.to_string(), cx + lw + ui.px(5.0), base + ui.px(1.0), Size::Small, Face::Hud, INK);
            }
        }

        let divider = |dx: f32| {
            draw_rectangle(dx, y + ui.px(12.0), 1.0, h - ui.px(24.0), PANEL_EDGE);
        };

        // Column B: accuracy per weapon used.
        let bx = ax + aw + ui.px(18.0);
        let bw = ui.px(200.0);
        divider(bx - ui.px(9.0));
        label("ACCURACY", bx);
        if !s.weapons.is_empty() {
            let overall = format!("{:.0}%", s.accuracy() * 100.0);
            self.fonts.text_at(ui, &overall, bx + bw, head, Size::Tiny, Face::Hud, INK, Align::Right);
        }
        let row_h = ui.px(19.0);
        let top = y + ui.px(30.0);
        if s.weapons.is_empty() {
            self.fonts.text(ui, "no shots fired", bx, top + row_h, Size::Small, Face::Ui, FAINT);
        }
        let icon_h = ui.px(8.0);
        let icon_w = icon_h * 2.4;
        let pct_w = ui.px(34.0);
        let kills_w = ui.px(30.0);
        for (i, line) in s.weapons.iter().take(5).enumerate() {
            let mid = top + row_h * (i as f32 + 0.5);
            icon_weapon(line.weapon, bx + icon_w * 0.5, mid, icon_h, DIM);
            let bar_x = bx + icon_w + ui.px(8.0);
            let bar_w = bw - (bar_x - bx) - pct_w - kills_w;
            let acc = line.accuracy();
            let color = if acc >= 0.4 {
                GOOD
            } else if acc >= 0.2 {
                ACCENT
            } else {
                WARN
            };
            bar(bar_x, mid - ui.px(2.5), bar_w, ui.px(5.0), acc, color, if line.fired > 0 { 1.0 } else { 0.4 });
            let base = mid + ui.cap(Size::Tiny) * 0.5;
            let pct = if line.fired > 0 { format!("{:.0}%", acc * 100.0) } else { "-".to_string() };
            self.fonts.text_at(ui, &pct, bar_x + bar_w + pct_w, base, Size::Tiny, Face::Hud, INK, Align::Right);
            let kills = format!("{}K", line.kills);
            let kc = if line.kills > 0 { DIM } else { alpha(FAINT, 0.7) };
            self.fonts.text_at(ui, &kills, bx + bw, base, Size::Tiny, Face::Hud, kc, Align::Right);
        }

        // Column C: medals, as a list with names while few, a grid when many.
        let cx0 = bx + bw + ui.px(18.0);
        let cw = x + w - pad - cx0;
        divider(cx0 - ui.px(9.0));
        label("MEDALS", cx0);
        let total = self.medal_tally.total();
        if total > 0 {
            self.fonts.text_at(ui, &total.to_string(), cx0 + cw, head, Size::Tiny, Face::Hud, INK, Align::Right);
        }
        let kinds: Vec<_> = self.medal_tally.iter().collect();
        if kinds.is_empty() {
            self.fonts.text(ui, "none this match", cx0, top + row_h, Size::Small, Face::Ui, FAINT);
        } else if kinds.len() <= LIST_ROWS {
            let row = ui.px(24.0);
            for (i, (medal, n)) in kinds.iter().enumerate() {
                let mid = top + ui.px(2.0) + row * (i as f32 + 0.5);
                let r = ui.px(9.0);
                draw_emblem(*medal, vec2(cx0 + r + ui.px(2.0), mid), r, time, 1.0);
                let base = mid + ui.cap(Size::Tiny) * 0.5;
                let color = mix(INK, medal_color(*medal), 0.5);
                self.fonts.text(ui, medal.title(), cx0 + r * 2.0 + ui.px(12.0), base, Size::Tiny, Face::Hud, color);
                self.fonts.text_at(ui, &format!("x{n}"), cx0 + cw, base, Size::Tiny, Face::Hud, DIM, Align::Right);
            }
        } else {
            let cell = ui.px(46.0);
            let per_row = ((cw / cell).floor() as usize).max(1);
            for (i, (medal, n)) in kinds.iter().take(per_row * 2).enumerate() {
                let (col, row) = (i % per_row, i / per_row);
                let c = vec2(cx0 + cell * (col as f32 + 0.5), top + ui.px(22.0) + row as f32 * ui.px(50.0));
                draw_emblem(*medal, c, ui.px(12.0), time, 1.0);
                if *n > 1 {
                    let label = format!("x{n}");
                    self.fonts.text_at(ui, &label, c.x, c.y + ui.px(28.0), Size::Tiny, Face::Hud, DIM, Align::Center);
                }
            }
        }
    }
}
