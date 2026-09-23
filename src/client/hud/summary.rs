//! The personal panel on the results screen: frag ratio, streak, accuracy per
//! weapon and the medals earned this match.

use macroquad::prelude::*;

use super::medals::{draw_emblem, medal_color};
use super::model::*;
use super::style::*;
use super::Hud;

/// Height in design pixels, so the scoreboard can make room for it.
pub(super) const SUMMARY_H: f32 = 138.0;
/// Up to this many kinds of medal are listed by name; more go in a grid.
const LIST_ROWS: usize = 4;
const GRID_PER_ROW: usize = 5;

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
        let divider = |dx: f32| {
            draw_rectangle(dx, y + ui.px(12.0), 1.0, h - ui.px(24.0), PANEL_EDGE);
        };

        // Column A: the frag ratio big, then the counting stats.
        let ax = x + pad;
        let aw = ui.px(200.0);
        label("YOUR MATCH", ax);
        let kd = s.kd();
        let kd_color = if s.kills == 0 && s.deaths == 0 {
            DIM
        } else if kd >= 1.0 {
            GOOD
        } else {
            INK
        };
        let kd_base = y + ui.px(68.0);
        let kdw = self.fonts.text(ui, &format!("{kd:.2}"), ax, kd_base, Size::Big, Face::Hud, kd_color);
        // The display fonts draw K like H, so the ratio is named in words.
        self.fonts.text(ui, "FRAG", ax + kdw + ui.px(8.0), kd_base - ui.px(14.0), Size::Tiny, Face::Hud, DIM);
        self.fonts.text(ui, "RATIO", ax + kdw + ui.px(8.0), kd_base, Size::Tiny, Face::Hud, DIM);
        let cells = [
            [("FRAGS", s.kills), ("DEATHS", s.deaths)],
            [("STREAK", s.best_streak), ("HEADSHOTS", s.headshots)],
        ];
        for (r, row) in cells.iter().enumerate() {
            let base = y + ui.px(98.0) + r as f32 * ui.px(21.0);
            for (c, (name, value)) in row.iter().enumerate() {
                let cx = ax + c as f32 * aw * 0.46;
                let lw = self.fonts.text(ui, name, cx, base, Size::Tiny, Face::Hud, FAINT);
                self.fonts.text(ui, &value.to_string(), cx + lw + ui.px(6.0), base + ui.px(1.0), Size::Small, Face::Hud, INK);
            }
        }

        // Column B: accuracy per weapon used.
        let bx = ax + aw + ui.px(18.0);
        let bw = ui.px(172.0);
        divider(bx - ui.px(9.0));
        label("ACCURACY", bx);
        if !s.weapons.is_empty() {
            let overall = format!("{:.0}%", s.accuracy() * 100.0);
            self.fonts.text_at(ui, &overall, bx + bw, head, Size::Tiny, Face::Hud, INK, Align::Right);
        }
        let top = y + ui.px(30.0);
        let row_h = ui.px(20.0);
        if s.weapons.is_empty() {
            self.fonts.text(ui, "no shots fired", bx, top + row_h, Size::Small, Face::Ui, FAINT);
        }
        let icon_h = ui.px(9.0);
        let icon_w = icon_h * 2.4;
        let pct_w = ui.px(40.0);
        for (i, line) in s.weapons.iter().take(5).enumerate() {
            let mid = top + row_h * (i as f32 + 0.5);
            icon_weapon(line.weapon, bx + icon_w * 0.5, mid, icon_h, DIM);
            let bar_x = bx + icon_w + ui.px(10.0);
            let bar_w = bw - (bar_x - bx) - pct_w;
            let acc = line.accuracy();
            let color = if acc >= 0.4 {
                GOOD
            } else if acc >= 0.2 {
                ACCENT
            } else {
                WARN
            };
            bar(bar_x, mid - ui.px(3.0), bar_w, ui.px(6.0), acc, color, if line.fired > 0 { 1.0 } else { 0.4 });
            let base = mid + ui.cap(Size::Tiny) * 0.5;
            let pct = if line.fired > 0 { format!("{:.0}%", acc * 100.0) } else { "-".to_string() };
            self.fonts.text_at(ui, &pct, bx + bw, base, Size::Tiny, Face::Hud, INK, Align::Right);
        }

        // Column C: medals, listed by name while few, in a grid when many.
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
            let r = ui.px(9.0);
            for (i, (medal, n)) in kinds.iter().enumerate() {
                let mid = top + ui.px(2.0) + row * (i as f32 + 0.5);
                draw_emblem(*medal, vec2(cx0 + r + ui.px(3.0), mid), r, time, 1.0);
                let base = mid + ui.cap(Size::Tiny) * 0.5;
                let color = mix(INK, medal_color(*medal), 0.5);
                self.fonts.text(ui, medal.title(), cx0 + r * 2.0 + ui.px(14.0), base, Size::Tiny, Face::Hud, color);
                self.times(ui, cx0 + cw, base, *n, DIM);
            }
        } else {
            let cell = cw / GRID_PER_ROW as f32;
            for (i, (medal, n)) in kinds.iter().take(GRID_PER_ROW * 2).enumerate() {
                let (col, row) = (i % GRID_PER_ROW, i / GRID_PER_ROW);
                let c = vec2(cx0 + cell * (col as f32 + 0.5), top + ui.px(22.0) + row as f32 * ui.px(50.0));
                draw_emblem(*medal, c, ui.px(12.0), time, 1.0);
                if *n > 1 {
                    let base = c.y + ui.px(29.0);
                    let tw = self.fonts.measure(ui, &n.to_string(), Size::Tiny, Face::Hud) + ui.px(9.0);
                    self.times(ui, c.x + tw * 0.5, base, *n, DIM);
                }
            }
        }
    }

    /// "x3", right-aligned at `right`, with a drawn cross: the display
    /// fonts' x looks like an H.
    fn times(&self, ui: &Ui, right: f32, base: f32, n: u32, color: Color) {
        let tw = self.fonts.text_at(ui, &n.to_string(), right, base, Size::Tiny, Face::Hud, color, Align::Right);
        let c = vec2(right - tw - ui.px(6.0), base - ui.cap(Size::Tiny) * 0.45);
        let d = ui.px(2.6);
        let t = ui.px(1.4).max(1.0);
        draw_line(c.x - d, c.y - d, c.x + d, c.y + d, t, alpha(color, 0.8));
        draw_line(c.x - d, c.y + d, c.x + d, c.y - d, t, alpha(color, 0.8));
    }
}
